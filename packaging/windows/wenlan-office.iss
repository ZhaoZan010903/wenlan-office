; WenLan Office (文澜办公) — Inno Setup 6 Per-User Windows Installer Script
; Builds a non-admin Windows x64 installer with file associations & shortcuts.
; Compile with: iscc /DAppVersion=0.1.0 packaging\windows\wenlan-office.iss

#ifndef AppVersion
  #define AppVersion "0.1.0"
#endif

#define AppName "文澜办公 WenLan Office"
#define AppShortName "WenLan Office"
#define AppPublisher "WenLan Team"
#define AppURL "https://github.com/ZhaoZan010903/wenlan-office"
#define AppExeName "wenlan-app.exe"
#define AppAssocPrefix "WenLanOffice"

[Setup]
AppId={{8E92D6B4-5C41-4A9E-B207-71F3A56D9C21}
AppName={#AppName}
AppVersion={#AppVersion}
AppVerName={#AppName} {#AppVersion}
AppPublisher={#AppPublisher}
AppPublisherURL={#AppURL}
AppSupportURL={#AppURL}
AppUpdatesURL={#AppURL}
DefaultDirName={localappdata}\Programs\WenLanOffice
DefaultGroupName={#AppName}
DisableProgramGroupPage=yes
PrivilegesRequired=lowest
PrivilegesRequiredOverridesAllowed=dialog
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
ChangesAssociations=yes
SetupIconFile=wenlan.ico
UninstallDisplayIcon={app}\{#AppExeName}
OutputDir=..\..\target\dist
OutputBaseFilename=wenlan-office-{#AppVersion}-windows-x64-setup
Compression=lzma2/ultra64
SolidCompression=yes
WizardStyle=modern
DisableWelcomePage=no

[Languages]
Name: "english"; MessagesFile: "compiler:Default.isl"

[Tasks]
Name: "desktopicon"; Description: "Create a &desktop shortcut (创建桌面快捷方式)"; GroupDescription: "Additional shortcuts:"; Flags: unchecked
Name: "assoc_office"; Description: "Register Office & PDF file associations (.docx, .xlsx, .pptx, .pdf, .md, .txt)"; GroupDescription: "File associations:"
Name: "contextmenu"; Description: "Add 'Open with WenLan Office' to Windows Explorer context menu"; GroupDescription: "Windows Explorer integration:"

[Files]
Source: "..\..\target\release\{#AppExeName}"; DestDir: "{app}"; Flags: ignoreversion
Source: "wenlan.ico"; DestDir: "{app}"; Flags: ignoreversion

[Icons]
Name: "{autoprograms}\{#AppShortName}"; Filename: "{app}\{#AppExeName}"; IconFilename: "{app}\wenlan.ico"
Name: "{autoprograms}\{#AppShortName} (Software Renderer)"; Filename: "{app}\{#AppExeName}"; Parameters: "--software"; IconFilename: "{app}\wenlan.ico"
Name: "{autodesktop}\{#AppShortName}"; Filename: "{app}\{#AppExeName}"; IconFilename: "{app}\wenlan.ico"; Tasks: desktopicon

[Registry]
; Per-user ProgID and file associations (HKCU\Software\Classes — no admin required)
Root: HKCU; Subkey: "Software\Classes\{#AppAssocPrefix}.Document"; ValueType: string; ValueName: ""; ValueData: "WenLan Office Document"; Flags: uninsdeletekey; Tasks: assoc_office
Root: HKCU; Subkey: "Software\Classes\{#AppAssocPrefix}.Document\DefaultIcon"; ValueType: string; ValueName: ""; ValueData: "{app}\wenlan.ico,0"; Tasks: assoc_office
Root: HKCU; Subkey: "Software\Classes\{#AppAssocPrefix}.Document\shell\open\command"; ValueType: string; ValueName: ""; ValueData: """{app}\{#AppExeName}"" ""%1"""; Tasks: assoc_office

Root: HKCU; Subkey: "Software\Classes\.docx\OpenWithProgids"; ValueType: string; ValueName: "{#AppAssocPrefix}.Document"; ValueData: ""; Flags: uninsdeletevalue; Tasks: assoc_office
Root: HKCU; Subkey: "Software\Classes\.xlsx\OpenWithProgids"; ValueType: string; ValueName: "{#AppAssocPrefix}.Document"; ValueData: ""; Flags: uninsdeletevalue; Tasks: assoc_office
Root: HKCU; Subkey: "Software\Classes\.pptx\OpenWithProgids"; ValueType: string; ValueName: "{#AppAssocPrefix}.Document"; ValueData: ""; Flags: uninsdeletevalue; Tasks: assoc_office
Root: HKCU; Subkey: "Software\Classes\.pdf\OpenWithProgids"; ValueType: string; ValueName: "{#AppAssocPrefix}.Document"; ValueData: ""; Flags: uninsdeletevalue; Tasks: assoc_office
Root: HKCU; Subkey: "Software\Classes\.md\OpenWithProgids"; ValueType: string; ValueName: "{#AppAssocPrefix}.Document"; ValueData: ""; Flags: uninsdeletevalue; Tasks: assoc_office
Root: HKCU; Subkey: "Software\Classes\.txt\OpenWithProgids"; ValueType: string; ValueName: "{#AppAssocPrefix}.Document"; ValueData: ""; Flags: uninsdeletevalue; Tasks: assoc_office

; Windows Explorer per-user context menu
Root: HKCU; Subkey: "Software\Classes\*\shell\OpenWithWenLan"; ValueType: string; ValueName: ""; ValueData: "使用文澜办公打开 (Open with WenLan Office)"; Flags: uninsdeletekey; Tasks: contextmenu
Root: HKCU; Subkey: "Software\Classes\*\shell\OpenWithWenLan"; ValueType: string; ValueName: "Icon"; ValueData: "{app}\wenlan.ico"; Tasks: contextmenu
Root: HKCU; Subkey: "Software\Classes\*\shell\OpenWithWenLan\command"; ValueType: string; ValueName: ""; ValueData: """{app}\{#AppExeName}"" ""%1"""; Tasks: contextmenu

[Run]
Filename: "{app}\{#AppExeName}"; Description: "Launch {#AppShortName}"; Flags: nowait postinstall skipifsilent
