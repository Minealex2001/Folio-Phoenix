; Folio installer for Windows (Inno Setup 6). Per user, no administrator rights.
;   iscc /DAppVersion=0.1.0 /DSourceDir=..\..\target\release /DOutputName=Folio-windows-x64-setup tools\windows\folio.iss
; Unsigned until the owner buys a certificate: Windows SmartScreen warns on first run.
#ifndef AppVersion
  #define AppVersion "0.0.0"
#endif
#ifndef SourceDir
  #define SourceDir "..\..\target\release"
#endif
#ifndef Channel
  #define Channel "main"
#endif
#if Channel == "nightly"
  ; Nightly is another app installed side by side: own AppId, name, folder and icons.
  #define AppIdGuid "{{6F0B1C6E-3C1B-4B7B-9E5E-F0110B4C0002}"
  #define AppTitle "Folio Nightly"
#else
  #define AppIdGuid "{{6F0B1C6E-3C1B-4B7B-9E5E-F0110B4C0001}"
  #define AppTitle "Folio"
#endif
#ifndef OutputName
  #define OutputName "Folio-windows-x64-setup"
#endif

[Setup]
AppId={#AppIdGuid}
AppName={#AppTitle}
AppVersion={#AppVersion}
AppPublisher=Alejandro Sánchez Pinto
AppPublisherURL=https://github.com/Minealex2001/Folio-Phoenix
DefaultDirName={localappdata}\Programs\{#AppTitle}
DefaultGroupName={#AppTitle}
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
Name: "{group}\{#AppTitle}"; Filename: "{app}\folio.exe"
Name: "{userdesktop}\{#AppTitle}"; Filename: "{app}\folio.exe"; Tasks: desktopicon

[Run]
Filename: "{app}\folio.exe"; Description: "{cm:LaunchProgram,{#AppTitle}}"; Flags: nowait postinstall skipifsilent
; The updater runs this installer silently with /FOLIORELAUNCH=1 and Folio must come back by itself.
; No `postinstall`/`skipifsilent` here, so it also runs in a silent install; `nowait` leaves Folio running
; after Setup exits. {param:Name|Default}: https://jrsoftware.org/ishelp/topic_consts.htm
; [Run] flags and Check: https://jrsoftware.org/ishelp/topic_runsection.htm
Filename: "{app}\folio.exe"; Parameters: "--updated"; Flags: nowait; Check: ShouldRelaunch

[Code]
function ShouldRelaunch: Boolean;
begin
  Result := ExpandConstant('{param:FOLIORELAUNCH|0}') = '1';
end;
