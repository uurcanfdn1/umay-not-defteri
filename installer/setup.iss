; Not Defteri - classic Windows installation wizard.
; Per-user installation: no administrator privileges required.
#define MyAppName "Not Defteri"
#ifndef MyAppVersion
  #define MyAppVersion "0.1.3"
#endif
#define MyAppPublisher "Umay"
#define MyAppExeName "Not-Defteri.exe"
#define MyAppURL "https://github.com/uurcanfdn1/umay-not-defteri"

[Setup]
AppId={{E32A5B70-BC5D-4B65-AB89-8E79FD24B126}
AppName={#MyAppName}
AppVersion={#MyAppVersion}
AppPublisher={#MyAppPublisher}
AppPublisherURL={#MyAppURL}
AppSupportURL={#MyAppURL}
AppUpdatesURL={#MyAppURL}
DefaultDirName={localappdata}\Programs\Umay\Not Defteri
DefaultGroupName=Not Defteri
DisableDirPage=no
DisableProgramGroupPage=yes
PrivilegesRequired=lowest
MinVersion=10.0
WizardStyle=modern
SetupIconFile=..\resources\app.ico
UninstallDisplayIcon={app}\{#MyAppExeName}
OutputDir=..\dist
OutputBaseFilename=Not-Defteri-Setup
Compression=lzma
SolidCompression=yes
CloseApplications=yes
RestartApplications=no
VersionInfoVersion={#MyAppVersion}.0

[Languages]
Name: "turkish"; MessagesFile: "compiler:Languages\Turkish.isl"
Name: "english"; MessagesFile: "compiler:Default.isl"

[Tasks]
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"; GroupDescription: "{cm:AdditionalIcons}"; Flags: unchecked

[Files]
Source: "..\{#MyAppExeName}"; DestDir: "{app}"; Flags: ignoreversion

[InstallDelete]
Type: files; Name: "{app}\Umay-Not-Defteri.exe"
Type: files; Name: "{autoprograms}\Umay\Umay Not Defteri.lnk"
Type: files; Name: "{autodesktop}\Umay Not Defteri.lnk"

[Icons]
Name: "{autoprograms}\{#MyAppName}"; Filename: "{app}\{#MyAppExeName}"; WorkingDir: "{app}"
Name: "{autodesktop}\{#MyAppName}"; Filename: "{app}\{#MyAppExeName}"; WorkingDir: "{app}"; Tasks: desktopicon

[Run]
Filename: "{app}\{#MyAppExeName}"; Description: "{cm:LaunchProgram,{#MyAppName}}"; Flags: nowait postinstall skipifsilent
