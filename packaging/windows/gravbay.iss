; Inno Setup script for Gravbay Windows installer (.exe).
; Required defines passed from scripts/package-windows.ps1:
;   /DAppVersion=<semver>  /DNumericVersion=<x.y.z.0>  /DArchName=<x86_64|arm64>
;   /DInnoArch=<x64compatible|arm64>  /DExePath=<path>  /DRepoRoot=<path>  /DOutDir=<path>

#ifndef AppVersion
  #error "AppVersion must be defined via /DAppVersion=..."
#endif
#ifndef NumericVersion
  #define NumericVersion "0.0.0.0"
#endif
#ifndef ArchName
  #define ArchName "x86_64"
#endif
#ifndef InnoArch
  #define InnoArch "x64compatible"
#endif
#ifndef AppIdGuid
  #define AppIdGuid "{{8E6F2D9B-4C3A-4E1B-9F70-2D8A6B5C4E01}"
#endif

[Setup]
AppId={#AppIdGuid}
AppName=Gravbay
AppVersion={#AppVersion}
AppVerName=Gravbay {#AppVersion}
AppPublisher=Gravbay Contributors
AppPublisherURL=https://github.com/GravSpace/gravbay
AppSupportURL=https://github.com/GravSpace/gravbay/issues
AppUpdatesURL=https://github.com/GravSpace/gravbay/releases
VersionInfoVersion={#NumericVersion}
VersionInfoProductVersion={#NumericVersion}
DefaultDirName={autopf}\Gravbay
DefaultGroupName=Gravbay
DisableProgramGroupPage=yes
PrivilegesRequired=lowest
PrivilegesRequiredOverridesAllowed=dialog
ArchitecturesAllowed={#InnoArch}
ArchitecturesInstallIn64BitMode={#InnoArch}
OutputDir={#OutDir}
OutputBaseFilename=gravbay-{#AppVersion}-windows-{#ArchName}-setup
SetupIconFile={#RepoRoot}\assets\icons\gravbay.ico
UninstallDisplayIcon={app}\gravbay.exe
LicenseFile={#RepoRoot}\LICENSE
Compression=lzma2/ultra64
SolidCompression=yes
WizardStyle=modern
CloseApplications=yes
RestartApplications=no

[Languages]
Name: "english"; MessagesFile: "compiler:Default.isl"

[Tasks]
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"; GroupDescription: "{cm:AdditionalIcons}"; Flags: unchecked

[Files]
Source: "{#ExePath}"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#RepoRoot}\LICENSE"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#RepoRoot}\NOTICE"; DestDir: "{app}"; Flags: ignoreversion

[Icons]
Name: "{autoprograms}\Gravbay"; Filename: "{app}\gravbay.exe"
Name: "{autodesktop}\Gravbay"; Filename: "{app}\gravbay.exe"; Tasks: desktopicon

[Run]
Filename: "{app}\gravbay.exe"; Description: "{cm:LaunchProgram,Gravbay}"; Flags: nowait postinstall skipifsilent
