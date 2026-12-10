; Folio installer for Windows (Inno Setup 6). Per user, no administrator rights.
;   iscc /DAppVersion=0.1.0 /DSourceDir=..\..\target\release /DOutputName=Folio-windows-x64-setup tools\windows\folio.iss
; Unsigned until the owner buys a certificate: Windows SmartScreen warns on first run.
#ifndef AppVersion
  #define AppVersion "0.0.0"
#endif
#ifndef SourceDir
  #define SourceDir "..\..\target\release"
#endif
#ifndef OutputName
  #define OutputName "Folio-windows-x64-setup"
#endif

[Setup]
AppId={{6F0B1C6E-3C1B-4B7B-9E5E-F0110B4C0001}
AppName=Folio
AppVersion={#AppVersion}
AppPublisher=Alejandro Sánchez Pinto
AppPublisherURL=https://github.com/Minealex2001/Folio-Phoenix
DefaultDirName={localappdata}\Programs\Folio
DefaultGroupName=Folio
DisableProgramGroupPage=yes
PrivilegesRequired=lowest
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
OutputDir=..\..\dist
OutputBaseFilename={#OutputName}
Compression=lzma2
SolidCompression=yes
WizardStyle=modern
LicenseFile=..\..\LICENSE
UninstallDisplayIcon={app}\folio.exe
CloseApplications=yes

[Languages]
Name: "spanish"; MessagesFile: "compiler:Languages\Spanish.isl"
Name: "english"; MessagesFile: "compiler:Default.isl"

[Tasks]
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"; Flags: unchecked

[Files]
Source: "{#SourceDir}\folio.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#SourceDir}\folio-meeting-worker.exe"; DestDir: "{app}"; Flags: ignoreversion skipifsourcedoesntexist
Source: "{#SourceDir}\*.dll"; DestDir: "{app}"; Flags: ignoreversion skipifsourcedoesntexist
Source: "..\..\THIRD-PARTY-NOTICES.md"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\..\LICENSE"; DestDir: "{app}"; DestName: "LICENSE.txt"; Flags: ignoreversion

[Icons]
Name: "{group}\Folio"; Filename: "{app}\folio.exe"
Name: "{userdesktop}\Folio"; Filename: "{app}\folio.exe"; Tasks: desktopicon

[Run]
Filename: "{app}\folio.exe"; Description: "{cm:LaunchProgram,Folio}"; Flags: nowait postinstall skipifsilent
