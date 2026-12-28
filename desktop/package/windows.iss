; Inno Setup script. Build with: iscc /DVersion=0.1.0 windows.iss
[Setup]
AppId={{A3D5B0F4-6E0C-4C1B-8B57-2F9D61C7E48A}
AppName=IngUn Downloader
AppVersion={#Version}
AppPublisher=IngUn Soft Tech
AppPublisherURL=https://github.com/erkawit/ingun-downloader
DefaultDirName={autopf}\IngUn Downloader
DisableProgramGroupPage=yes
PrivilegesRequired=lowest
PrivilegesRequiredOverridesAllowed=commandline
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
MinVersion=10.0.17763
OutputDir=..\..\dist
OutputBaseFilename=IngUn-Downloader-Setup-x64
WizardImageFile=..\..\assets\wizard.bmp
WizardSmallImageFile=..\..\assets\wizard-small.bmp
SetupIconFile=..\..\assets\icon.ico
UninstallDisplayIcon={app}\IngUnDownloader.exe
Compression=lzma2/max
SolidCompression=yes
WizardStyle=modern
CloseApplications=force
RestartApplications=no

[Languages]
Name: th; MessagesFile: "compiler:Languages\Thai.isl,compiler:Default.isl"
Name: en; MessagesFile: "compiler:Default.isl"

[Files]
Source: "..\..\dist\IngUnDownloader.exe"; DestDir: "{app}"; Flags: ignoreversion

[Icons]
; The identifier lets the app show notifications under its own name.
Name: "{autoprograms}\IngUn Downloader"; Filename: "{app}\IngUnDownloader.exe"; AppUserModelID: "com.ingun.downloader"
Name: "{autodesktop}\IngUn Downloader"; Filename: "{app}\IngUnDownloader.exe"; Tasks: desktopicon; AppUserModelID: "com.ingun.downloader"

[Tasks]
Name: desktopicon; Description: "{cm:CreateDesktopIcon}"

[Run]
Filename: "{app}\IngUnDownloader.exe"; Description: "{cm:LaunchProgram,IngUn Downloader}"; Flags: nowait postinstall skipifsilent
; An update opens the new version by itself.
Filename: "{app}\IngUnDownloader.exe"; Parameters: "--updated"; Flags: nowait; Check: IsUpdate

[UninstallRun]
Filename: "{sys}\taskkill.exe"; Parameters: "/F /IM IngUnDownloader.exe"; Flags: runhidden; RunOnceId: "End"

[Code]
function IsUpdate: Boolean;
begin
  Result := ExpandConstant('{param:UPDATE|0}') = '1';
end;
