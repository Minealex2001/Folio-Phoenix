; Folio installer for Windows (Inno Setup 6). Per user, no administrator rights.
;   iscc /DAppVersion=0.1.0 /DFileVersion=0.1.0 /DSourceDir=..\..\dist\stage /DIconFile=..\..\dist\icons\folio.ico
;        /DOutputName=Folio-0.1.0-windows-x64-setup tools\windows\folio.iss
; SourceDir holds what is installed: folio.exe, folio-meeting-worker.exe and its DLLs (the release workflow
; stages them). Signing (docs/FIRMA.md): with /DSign and a sign tool named "folio" defined on ISCC's command
; line (/Sfolio=...), Setup and its uninstaller are signed; without them nothing is, and Windows SmartScreen
; warns on first run.
#ifndef AppVersion
  #define AppVersion "0.0.0"
#endif
; Numeric a.b.c for the version resource of Setup itself (AppVersion may be 0.1.0-nightly.202612110400).
#ifndef FileVersion
  #define FileVersion "0.0.0"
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
  ; The names Folio itself writes under HKCU (crates/update/src/channel.rs: prog_id, autostart_name).
  #define ProgId "Folio.Backup.Nightly"
#else
  #define AppIdGuid "{{6F0B1C6E-3C1B-4B7B-9E5E-F0110B4C0001}"
  #define AppTitle "Folio"
  #define ProgId "Folio.Backup"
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
VersionInfoVersion={#FileVersion}
VersionInfoProductVersion={#FileVersion}
VersionInfoProductTextVersion={#AppVersion}
VersionInfoDescription={#AppTitle} Setup
#ifdef IconFile
SetupIconFile={#IconFile}
#endif
#ifdef Sign
; https://jrsoftware.org/ishelp/topic_setup_signtool.htm: signs Setup and the uninstaller.
SignTool=folio $f
SignToolRetryCount=3
#endif

[Languages]
Name: "spanish"; MessagesFile: "compiler:Languages\Spanish.isl"
Name: "english"; MessagesFile: "compiler:Default.isl"

[Tasks]
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"; Flags: unchecked

[Files]
Source: "{#SourceDir}\folio.exe"; DestDir: "{app}"; Flags: ignoreversion
; The meeting worker (whisper.cpp with Vulkan) and sherpa-onnx's two DLLs (speaker separation).
Source: "{#SourceDir}\folio-meeting-worker.exe"; DestDir: "{app}"; Flags: ignoreversion skipifsourcedoesntexist
Source: "{#SourceDir}\*.dll"; DestDir: "{app}"; Flags: ignoreversion skipifsourcedoesntexist
; Quill's engine: its worker and the official llama-server build (Vulkan) in llama\ (x.ps1 llm).
Source: "{#SourceDir}\folio-llm-worker.exe"; DestDir: "{app}"; Flags: ignoreversion skipifsourcedoesntexist
Source: "{#SourceDir}\llama\*"; DestDir: "{app}\llama"; Flags: ignoreversion recursesubdirs skipifsourcedoesntexist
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

// Uninstalling leaves nothing of Folio's in the registry: Folio itself writes, per user, the .foliobackup
// association (crates/app/src/file_assoc.rs) and, when «Abrir al iniciar» is on, a Run value
// (crates/app/src/autostart.rs). Only what points at this installation is removed: another edition (Folio
// and Folio Nightly sit side by side) keeps its own. The notebooks (the data folder) are never touched.
// Support functions: https://jrsoftware.org/ishelp/topic_isxfunc_regdeletekeyincludingsubkeys.htm and
// https://jrsoftware.org/ishelp/topic_scriptevents.htm (CurUninstallStepChanged).
function PointsHere(const Value: String): Boolean;
begin
  Result := Pos(Lowercase(ExpandConstant('{app}\folio.exe')), Lowercase(Value)) > 0;
end;

procedure CurUninstallStepChanged(CurUninstallStep: TUninstallStep);
var
  Value, Classes, Run: String;
begin
  if CurUninstallStep <> usPostUninstall then Exit;
  Classes := 'Software\Classes\';
  if RegQueryStringValue(HKCU, Classes + '{#ProgId}\shell\open\command', '', Value) and PointsHere(Value) then
  begin
    RegDeleteKeyIncludingSubkeys(HKCU, Classes + '{#ProgId}');
    if RegQueryStringValue(HKCU, Classes + '.foliobackup', '', Value) and (Value = '{#ProgId}') then
      RegDeleteValue(HKCU, Classes + '.foliobackup', '');
    RegDeleteValue(HKCU, Classes + '.foliobackup\OpenWithProgids', '{#ProgId}');
    RegDeleteKeyIfEmpty(HKCU, Classes + '.foliobackup\OpenWithProgids');
    RegDeleteKeyIfEmpty(HKCU, Classes + '.foliobackup');
  end;
  Run := 'Software\Microsoft\Windows\CurrentVersion\Run';
  if RegQueryStringValue(HKCU, Run, '{#AppTitle}', Value) and PointsHere(Value) then
    RegDeleteValue(HKCU, Run, '{#AppTitle}');
end;
