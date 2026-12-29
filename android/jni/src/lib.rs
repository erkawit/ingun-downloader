//! The core for the Android app. `com.ingun.downloader.Native` declares the same functions.

use ingun_core::{Config, Core};
use jni::{
    Env, EnvUnowned, JValue, JavaVM,
    errors::{Result, ThrowRuntimeExAndDefault},
    jni_sig, jni_str,
    objects::{JClass, JString},
    refs::Global,
    sys::{jboolean, jlong},
};
use serde_json::Value;
use std::sync::{Arc, OnceLock};

struct App {
    core: OnceLock<Arc<Core>>,
    /// The class of the app. Threads that Java did not start cannot look it up themselves.
    class: Global<JClass<'static>>,
}

static APP: OnceLock<App> = OnceLock::new();

fn core() -> Option<&'static Arc<Core>> {
    APP.get()?.core.get()
}

/// Calls the app from any thread.
fn call(what: impl FnOnce(&mut Env, &JClass) -> Result<()>) {
    let Some(app) = APP.get() else { return };
    let done: Result<()> = JavaVM::singleton().and_then(|vm| vm.attach_current_thread(|env| what(env, &app.class)));
    if let Err(e) = done {
        eprintln!("could not call the app: {e}");
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_ingun_downloader_Native_start<'l>(mut env: EnvUnowned<'l>, class: JClass<'l>, data: JString<'l>, downloads: JString<'l>) {
    // The test server of android/test.py.
    #[cfg(feature = "testing")]
    unsafe {
        std::env::set_var("INGUN_UPDATES", "http://127.0.0.1:8123/update")
    };
    env.with_env(|env| -> Result<()> {
        let config = Config { data: data.try_to_string(env)?.into(), downloads: downloads.try_to_string(env)?.into(), apps: None, kind: "android".into() };
        let class = env.new_global_ref(class)?;
        let app = APP.get_or_init(|| App { core: OnceLock::new(), class });
        app.core.get_or_init(|| {
            Core::start(config, Box::new(|message| {
                call(|env, class| {
                    let text = env.new_string(message.to_string())?;
                    env.call_static_method(class, jni_str!("say"), jni_sig!("(Ljava/lang/String;)V"), &[JValue::Object(&text)])?;
                    Ok(())
                });
            }))
        });
        Ok(())
    }).resolve::<ThrowRuntimeExAndDefault>();
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_ingun_downloader_Native_send<'l>(mut env: EnvUnowned<'l>, _class: JClass<'l>, command: JString<'l>) {
    env.with_env(|env| -> Result<()> {
        let command: Value = serde_json::from_str(&command.try_to_string(env)?).unwrap_or_default();
        if let Some(core) = core() {
            core.command(&command);
        }
        Ok(())
    }).resolve::<ThrowRuntimeExAndDefault>();
}

/// Hands over a job of the browser. The answer comes through `answered` with the same ticket.
/// Returns the number of the question, or 0 if there is none.
#[unsafe(no_mangle)]
pub extern "system" fn Java_com_ingun_downloader_Native_offer<'l>(mut env: EnvUnowned<'l>, _class: JClass<'l>, job: JString<'l>, known: jboolean, ticket: jlong) -> jlong {
    env.with_env(|env| -> Result<jlong> {
        let job: Value = serde_json::from_str(&job.try_to_string(env)?).unwrap_or_default();
        let answer = move |state: &str, token: &str| {
            call(|env, class| {
                let (state, token) = (env.new_string(state)?, env.new_string(token)?);
                env.call_static_method(class, jni_str!("answered"), jni_sig!("(JLjava/lang/String;Ljava/lang/String;)V"), &[JValue::Long(ticket), JValue::Object(&state), JValue::Object(&token)])?;
                Ok(())
            });
        };
        Ok(core().and_then(|core| core.offer(&job, known, Box::new(answer))).unwrap_or(0) as jlong)
    }).resolve::<ThrowRuntimeExAndDefault>()
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_ingun_downloader_Native_withdraw(_env: EnvUnowned, _class: JClass, id: jlong) {
    if let Some(core) = core() {
        core.withdraw(id as u64);
    }
}

/// One download as JSON, or "null".
#[unsafe(no_mangle)]
pub extern "system" fn Java_com_ingun_downloader_Native_item<'l>(mut env: EnvUnowned<'l>, _class: JClass<'l>, id: jlong) -> JString<'l> {
    env.with_env(|env| -> Result<JString<'l>> {
        let item = core().and_then(|core| core.item(id as u64));
        let mut value = serde_json::to_value(&item).unwrap_or_default();
        if let Some(item) = item {
            value["path"] = item.path().to_string_lossy().into();
        }
        env.new_string(value.to_string())
    }).resolve::<ThrowRuntimeExAndDefault>()
}

/// The checked file of the new version, or an empty text.
#[unsafe(no_mangle)]
pub extern "system" fn Java_com_ingun_downloader_Native_updateFile<'l>(mut env: EnvUnowned<'l>, _class: JClass<'l>) -> JString<'l> {
    env.with_env(|env| -> Result<JString<'l>> {
        let file = core().and_then(|core| core.update_file()).unwrap_or_default();
        env.new_string(file.to_string_lossy())
    }).resolve::<ThrowRuntimeExAndDefault>()
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_ingun_downloader_Native_busy(_env: EnvUnowned, _class: JClass) -> jboolean {
    core().is_some_and(|core| core.is_busy())
}
