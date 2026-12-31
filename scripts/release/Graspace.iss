[Setup]
AppId=Graspace
AppName=Graspace
AppVersion={#Version}
DefaultDirName={localappdata}\Programs\Graspace
PrivilegesRequired=lowest
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
DisableProgramGroupPage=yes
CloseApplications=no
RestartApplications=no
OutputDir=..\..\target\dist
OutputBaseFilename=Graspace-v{#Version}-windows-x64
UninstallDisplayIcon={app}\{#Version}\gsp-gui.exe

; A running core and its ConPTY workers can still have the old images mapped.
[Files]
Source: "..\..\target\package\*"; DestDir: "{app}\{#Version}"; Flags: recursesubdirs ignoreversion

[Icons]
Name: "{userprograms}\Graspace"; Filename: "{app}\{#Version}\gsp-gui.exe"; WorkingDir: "{%USERPROFILE}"

[Code]
procedure CurStepChanged(CurStep: TSetupStep);
var
  Status: Integer;
begin
  if CurStep = ssPostInstall then begin
    if not Exec(ExpandConstant('{app}\{#Version}\gsp-daemon.exe'), '--upgrade',
                ExpandConstant('{%USERPROFILE}'), SW_HIDE, ewWaitUntilTerminated, Status) or (Status <> 0) then
      RaiseException('Could not restart Graspace. Open Graspace from the Start menu to try again.');
  end;
end;
