#define GuiPath "{app}\{code:ActiveVersion}\gsp-gui.exe"

[Setup]
AppId=Graspace
AppName=Graspace
AppVersion={code:ActiveVersion}
AppVerName=Graspace version {#Version}
UninstallDisplayName=Graspace version {code:ActiveVersion}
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
Source: "..\..\target\package\*"; Excludes: "gsp-daemon.exe"; DestDir: "{app}\{#Version}"; Flags: recursesubdirs ignoreversion
; Finish the handoff after extraction but before Setup resolves shortcut and uninstall targets.
Source: "..\..\target\package\gsp-daemon.exe"; DestDir: "{app}\{#Version}"; Flags: ignoreversion; AfterInstall: Upgrade

[Tasks]
Name: "startmenuicon"; Description: "Create a &Start menu shortcut"
Name: "desktopicon"; Description: "Create a &desktop shortcut"; Flags: unchecked

[Icons]
Name: "{userprograms}\Graspace"; Filename: "{#GuiPath}"; WorkingDir: "{%USERPROFILE}"; Tasks: startmenuicon
Name: "{userdesktop}\Graspace"; Filename: "{#GuiPath}"; WorkingDir: "{%USERPROFILE}"; Tasks: desktopicon

[Code]
var
  Previous: String;
  Failed: Boolean;

function ActiveVersion(Param: String): String;
begin
  if Failed then Result := Previous else Result := '{#Version}';
end;

function ShouldSkipPage(PageID: Integer): Boolean;
begin
  Result := (PageID = wpSelectTasks) and (WizardForm.PrevAppDir <> '');
end;

procedure Upgrade;
var
  Status: Integer;
  Daemon: String;
begin
  if not RegQueryStringValue(HKCU, 'Software\Microsoft\Windows\CurrentVersion\Uninstall\Graspace_is1',
                             'DisplayVersion', Previous) then Exit;
  Daemon := ExpandConstant('{app}\') + Previous + '\gsp-daemon.exe';
  if not FileExists(Daemon) then Exit;
  Failed := not Exec(ExpandConstant('{app}\{#Version}\gsp-daemon.exe'), '--upgrade "' + Daemon + '"',
                     ExpandConstant('{%USERPROFILE}'), SW_HIDE, ewWaitUntilTerminated, Status) or (Status <> 0);
end;

procedure CurPageChanged(CurPageID: Integer);
begin
  if Failed and (CurPageID = wpFinished) then begin
    WizardForm.FinishedHeadingLabel.Caption := 'Could not update Graspace';
    WizardForm.FinishedLabel.Caption := 'Graspace is still on version ' + Previous + '.';
  end;
end;

function GetCustomSetupExitCode: Integer;
begin
  if Failed then Result := 1 else Result := 0;
end;
