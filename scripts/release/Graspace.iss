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
SetupIconFile=..\..\icons\graspace.ico
UninstallDisplayIcon={#GuiPath}

; A running core and its ConPTY workers can still have the old images mapped.
[Files]
#if Pin != "legacy"
Source: "{#Package}\herdr\graspace-files.txt"; DestName: "runtime-inventory.txt"; Flags: dontcopy
Source: "{#Package}\..\runtime-hashes.txt"; Flags: dontcopy
Source: "{#Package}\herdr\*"; DestDir: "{app}\herdr-{#Pin}"; Flags: recursesubdirs ignoreversion; Check: InstallRuntime
Source: "{#Package}\*"; Excludes: "herdr\*,gsp-daemon.exe,graspace-files.txt"; DestDir: "{app}\{#Version}"; Flags: recursesubdirs ignoreversion
#else
Source: "{#Package}\*"; Excludes: "gsp-daemon.exe,graspace-files.txt"; DestDir: "{app}\{#Version}"; Flags: recursesubdirs ignoreversion
#endif
Source: "{#Package}\graspace-files.txt"; DestDir: "{app}\{#Version}"; Flags: ignoreversion; BeforeInstall: StageManifest
; Finish the handoff after extraction but before Setup resolves shortcut and uninstall targets.
Source: "{#Package}\gsp-daemon.exe"; DestDir: "{app}\{#Version}"; Flags: ignoreversion; AfterInstall: Upgrade

[Tasks]
Name: "startmenuicon"; Description: "Create a &Start menu shortcut"
Name: "desktopicon"; Description: "Create a &desktop shortcut"; Flags: unchecked

[Icons]
Name: "{userprograms}\Graspace"; Filename: "{#GuiPath}"; WorkingDir: "{%USERPROFILE}"; Tasks: startmenuicon
Name: "{userdesktop}\Graspace"; Filename: "{#GuiPath}"; WorkingDir: "{%USERPROFILE}"; Tasks: desktopicon

[UninstallDelete]
#if Pin != "legacy"
Type: files; Name: "{app}\herdr-{#Pin}\.graspace-installed"
Type: dirifempty; Name: "{app}\herdr-{#Pin}"
#endif
Type: files; Name: "{app}\{#Version}\.graspace-installed"
Type: dirifempty; Name: "{app}\{#Version}"
Type: dirifempty; Name: "{app}"

[Code]
var
  Previous: String;
  Failed: Boolean;
#if Pin != "legacy"
  Runtime: String;
  Reuse: Boolean;

function Attributes(Path: String): LongWord;
  external 'GetFileAttributesW@kernel32.dll stdcall';

function Plain(Path: String): Boolean;
begin
  Result := (Attributes(Path) and $400) = 0;
end;

// Every file must match this package. Setup repairs any other folder by copying over it.
function Complete(Lines: TArrayOfString): Boolean;
var
  Receipt: String;
  Hashes: TArrayOfString;
  I: Integer;
begin
  Result := False;
  Receipt := Runtime + '.graspace-installed';
  if not FileExists(Receipt) then Receipt := Runtime + 'graspace-files.txt';
  if not FileExists(Receipt) or not Plain(Receipt) then Exit;
  if GetSHA256OfFile(ExpandConstant('{tmp}\runtime-inventory.txt')) <> GetSHA256OfFile(Receipt) then Exit;
  if not LoadStringsFromFile(ExpandConstant('{tmp}\runtime-hashes.txt'), Hashes) then Exit;
  for I := 1 to GetArrayLength(Lines) - 1 do begin
    if Hashes[I - 1] = '-' then begin
      if not DirExists(Runtime + Lines[I]) then Exit;
    end else begin
      if not FileExists(Runtime + Lines[I]) then Exit;
      if CompareText(GetSHA256OfFile(Runtime + Lines[I]), Hashes[I - 1]) <> 0 then Exit;
    end;
  end;
  Result := True;
end;

// Windows lets a folder be renamed while its programs run, but never lets them be opened for writing.
function InUse(Path: String): Boolean;
begin
  Result := False;
  if not FileExists(Path) then Exit;
  try
    TFileStream.Create(Path, fmOpenReadWrite or fmShareExclusive).Free;
  except
    Result := True;
  end;
end;

function PrepareToInstall(var NeedsRestart: Boolean): String;
var
  Lines: TArrayOfString;
  I: Integer;
begin
  Runtime := ExpandConstant('{app}\herdr-{#Pin}\');
  Reuse := False;
  if not DirExists(Runtime) then Exit;
  ExtractTemporaryFile('runtime-inventory.txt');
  ExtractTemporaryFile('runtime-hashes.txt');
  Result := 'Delete this folder, then run Setup again:' + #13#10 + RemoveBackslash(Runtime);
  if not Plain(RemoveBackslash(Runtime)) then Exit;
  if not LoadStringsFromFile(ExpandConstant('{tmp}\runtime-inventory.txt'), Lines) then Exit;
  for I := 1 to GetArrayLength(Lines) - 1 do
    if (FileExists(Runtime + Lines[I]) or DirExists(Runtime + Lines[I])) and not Plain(Runtime + Lines[I]) then Exit;
  Reuse := Complete(Lines);
  if not Reuse then begin
    Result := 'Graspace is still running. Quit it or restart Windows, then run Setup again.';
    for I := 1 to GetArrayLength(Lines) - 1 do
      if InUse(Runtime + Lines[I]) then Exit;
    // An old receipt would vouch for the folder before the copy finishes.
    DeleteFile(Runtime + '.graspace-installed');
  end;
  Result := '';
end;

function InstallRuntime: Boolean;
begin
  Result := not Reuse;
end;
#endif

function ActiveVersion(Param: String): String;
begin
  if Failed then Result := Previous else Result := '{#Version}';
end;

function ShouldSkipPage(PageID: Integer): Boolean;
begin
  Result := (PageID = wpSelectTasks) and (WizardForm.PrevAppDir <> '');
end;

// A reinstall must pass the same readiness check as a first upgrade.
procedure StageManifest;
begin
  RenameFile(ExpandConstant('{app}\{#Version}\.graspace-installed'),
             ExpandConstant('{app}\{#Version}\graspace-files.txt'));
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

procedure CurStepChanged(CurStep: TSetupStep);
begin
  if (CurStep = ssPostInstall) and not Failed then begin
    if not RenameFile(ExpandConstant('{app}\{#Version}\graspace-files.txt'),
                      ExpandConstant('{app}\{#Version}\.graspace-installed')) then Exit;
#if Pin != "legacy"
    if not FileExists(Runtime + '.graspace-installed') then
      RenameFile(Runtime + 'graspace-files.txt', Runtime + '.graspace-installed');
#endif
  end;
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

procedure CurUninstallStepChanged(CurUninstallStep: TUninstallStep);
var
  Status: Integer;
begin
  if CurUninstallStep <> usUninstall then Exit;
  while True do begin
    if Exec(ExpandConstant('{app}\{#Version}\gsp-daemon.exe'), '--stop', ExpandConstant('{%USERPROFILE}'),
            SW_HIDE, ewWaitUntilTerminated, Status) then begin
      if Status = 0 then Exit;
      if Status = 1 then begin
        if UninstallSilent then Abort;
        if MsgBox('Graspace is still running. Quit it, then try again.', mbError,
                  MB_RETRYCANCEL) <> IDRETRY then Abort;
        Continue;
      end;
    end;
    // A missing or damaged helper cannot verify shutdown.
    if UninstallSilent then Abort;
    if MsgBox('Could not stop Graspace. Quit Graspace before continuing. Have you quit it?',
              mbConfirmation, MB_YESNO or MB_DEFBUTTON2) <> IDYES then Abort;
    Exit;
  end;
end;
