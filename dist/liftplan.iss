; The release workflow passes the version from Cargo.toml with
; /DAppVersion=x.y.z. A plain build uses the version below.
#ifndef AppVersion
  #define AppVersion "0.1.0"
#endif

[Setup]
AppName=Liftplan
AppVersion={#AppVersion}
AppPublisher=sofar@foo-projects.org
AppPublisherURL=https://github.com/sofar/liftplan
AppSupportURL=https://github.com/sofar/liftplan/issues
DefaultDirName={autopf}\Liftplan
DefaultGroupName=Liftplan
OutputDir=..\target
OutputBaseFilename=LiftplanSetup-{#AppVersion}
Compression=lzma
SolidCompression=yes
WizardStyle=modern
SetupIconFile=..\assets\icon.ico
UninstallDisplayIcon={app}\liftplan.exe
LicenseFile=..\LICENSE
; Tell Windows to refresh file icons after the .wif association changes.
ChangesAssociations=yes

[Files]
Source: "..\target\release\liftplan.exe"; DestDir: "{app}"; Flags: ignoreversion
; The extra loom drivers. The Compu-Dobby II driver (dobby2.lua) is built
; into the program, so it is left out here.
Source: "..\looms\*.lua"; Excludes: "dobby2.lua"; DestDir: "{app}\looms"; Flags: ignoreversion
Source: "..\looms\template.lua.example"; DestDir: "{app}\looms"; Flags: ignoreversion
Source: "..\LICENSE"; DestDir: "{app}"; DestName: "LICENSE.txt"; Flags: ignoreversion
Source: "THIRD-PARTY-LICENSES.txt"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\README.md"; DestDir: "{app}"; Flags: ignoreversion

[Icons]
Name: "{group}\Liftplan"; Filename: "{app}\liftplan.exe"
Name: "{commondesktop}\Liftplan"; Filename: "{app}\liftplan.exe"; Tasks: desktopicon

[Tasks]
Name: "desktopicon"; Description: "Create a &desktop shortcut"; GroupDescription: "Additional icons:"
Name: "wifassoc"; Description: "Open .wif weaving files with Liftplan"; GroupDescription: "File types:"

[Run]
Filename: "{app}\liftplan.exe"; Description: "Launch Liftplan"; Flags: nowait postinstall skipifsilent

; Open .wif files with Liftplan. The keys go under HKA, which is the current
; user or all users, matching how the installer runs. Liftplan.WIF names the
; file type. The uninstaller removes the keys again.
[Registry]
Root: HKA; Subkey: "Software\Classes\.wif\OpenWithProgids"; ValueType: string; ValueName: "Liftplan.WIF"; ValueData: ""; Flags: uninsdeletevalue; Tasks: wifassoc
Root: HKA; Subkey: "Software\Classes\Liftplan.WIF"; ValueType: string; ValueName: ""; ValueData: "Weaving draft (WIF)"; Flags: uninsdeletekey; Tasks: wifassoc
Root: HKA; Subkey: "Software\Classes\Liftplan.WIF\DefaultIcon"; ValueType: string; ValueName: ""; ValueData: "{app}\liftplan.exe,0"; Tasks: wifassoc
Root: HKA; Subkey: "Software\Classes\Liftplan.WIF\shell\open\command"; ValueType: string; ValueName: ""; ValueData: """{app}\liftplan.exe"" ""%1"""; Tasks: wifassoc
Root: HKA; Subkey: "Software\Classes\Applications\liftplan.exe\SupportedTypes"; ValueType: string; ValueName: ".wif"; ValueData: ""; Flags: uninsdeletekey; Tasks: wifassoc
