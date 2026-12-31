#define GuiPath "{app}\" + Version + "\gsp-gui.exe"

[Setup]
AppId=Graspace
AppName=Graspace
AppVersion={#Version}
DefaultDirName={localappdata}\Programs\Graspace
DisableDirPage=auto
UsePreviousAppDir=yes
UsePreviousTasks=yes
PrivilegesRequired=lowest
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
DisableProgramGroupPage=yes
CloseApplications=no
RestartApplications=no
OutputDir=..\..\target\dist
OutputBaseFilename=Graspace-v{#Version}-windows-x64
UninstallDisplayIcon={#GuiPath}

; A running core and its ConPTY workers can still have the old images mapped.
[Files]
Source: "..\..\target\package\*"; DestDir: "{app}\{#Version}"; Flags: recursesubdirs ignoreversion

[Tasks]
Name: "startmenuicon"; Description: "Create a &Start menu shortcut"
Name: "desktopicon"; Description: "Create a &desktop shortcut"; Flags: unchecked

[Icons]
Name: "{userprograms}\Graspace"; Filename: "{#GuiPath}"; WorkingDir: "{%USERPROFILE}"; Tasks: startmenuicon
Name: "{userdesktop}\Graspace"; Filename: "{#GuiPath}"; WorkingDir: "{%USERPROFILE}"; Tasks: desktopicon

[Code]
function ShouldSkipPage(PageID: Integer): Boolean;
begin
  Result := (PageID = wpSelectTasks) and (WizardForm.PrevAppDir <> '');
end;

procedure CurStepChanged(CurStep: TSetupStep);
var
  Status: Integer;
begin
  if CurStep = ssPostInstall then begin
    if not Exec(ExpandConstant('{app}\{#Version}\gsp-daemon.exe'), '--upgrade',
                ExpandConstant('{%USERPROFILE}'), SW_HIDE, ewWaitUntilTerminated, Status) or (Status <> 0) then
      RaiseException('Could not restart Graspace. Open "' + ExpandConstant('{#GuiPath}') + '" to try again.');
  end;
end;
