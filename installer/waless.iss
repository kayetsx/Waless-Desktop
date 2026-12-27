; Builds waless-setup.exe: ISCC installer\waless.iss, after cargo build --release.
; A public build lies elsewhere: ISCC /DExe=..\target\public\release\waless.exe
#ifndef Exe
  #define Exe "..\target\release\waless.exe"
#endif
#define Version GetStringFileInfo(Exe, "ProductVersion")
; Other names let a test run beside the real Waless: ISCC /DName=... /DTray=... /DId=...
#ifndef Name
  #define Name "Waless"
  #define Tray "WalessTray"
  #define Id "{{6C0C7B0E-7B0B-4F5B-9C55-2B1C7E0D8A41}"
#endif

[Setup]
AppId={#Id}
AppName={#Name}
AppVersion={#Version}
AppPublisher=Kaye
AppPublisherURL=https://github.com/kayetsx/Waless-Desktop
; For this user only, so Windows does not ask for an administrator.
PrivilegesRequired=lowest
DefaultDirName={localappdata}\Programs\{#Name}
DisableProgramGroupPage=yes
DisableDirPage=yes
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
MinVersion=10.0.17763
OutputDir=..\target\installer
OutputBaseFilename={#Name}-setup-{#Version}
; A copy of the icon build.rs makes from src/logo.rs.
SetupIconFile=waless.ico
UninstallDisplayIcon={app}\waless.exe
WizardStyle=modern
Compression=lzma2
SolidCompression=yes
; Waless is closed in the code below, so that it can save its keys first.
CloseApplications=no

[Tasks]
Name: desktop; Description: "Put an icon on the desktop"

[Files]
Source: "{#Exe}"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\assets\emoji-license.txt"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\vendor\iced_tiny_skia\LICENSE"; DestDir: "{app}"; DestName: "iced-license.txt"; Flags: ignoreversion

[InstallDelete]
; The Start menu entry of the first installer.
Type: files; Name: "{autoprograms}\{#Name}.lnk"

[Icons]
; Windows search looks at this name, so "whatsapp" finds it as well as "waless".
Name: "{autoprograms}\{#Name} for WhatsApp"; Filename: "{app}\waless.exe"
Name: "{autodesktop}\{#Name}"; Filename: "{app}\waless.exe"; Tasks: desktop

[Run]
Filename: "{app}\waless.exe"; Description: "Open Waless"; Flags: nowait postinstall skipifsilent

[Code]
function Busy(File: String): Boolean;
var
  Stream: TFileStream;
begin
  Result := False;
  if FileExists(File) then
    try
      Stream := TFileStream.Create(File, fmOpenReadWrite or fmShareExclusive);
      Stream.Free;
    except
      Result := True;
    end;
end;

{ Asks a running Waless to quit, as its tray menu does, and waits until it has. }
function Closed: Boolean;
var
  Window: HWND;
  I: Integer;
begin
  Window := FindWindowByClassName('{#Tray}');
  if Window <> 0 then
    PostMessage(Window, $0111, 2, 0);
  for I := 1 to 60 do
  begin
    if (FindWindowByClassName('{#Tray}') = 0) and not Busy(ExpandConstant('{app}\waless.exe')) then
      break;
    Sleep(250);
  end;
  Result := (FindWindowByClassName('{#Tray}') = 0) and not Busy(ExpandConstant('{app}\waless.exe'));
end;

function PrepareToInstall(var NeedsRestart: Boolean): String;
begin
  if not Closed then
    Result := 'Waless is still open. Right-click its icon beside the clock, choose Quit, then try again.';
end;

function InitializeUninstall: Boolean;
begin
  Result := Closed;
  if not Result then
    MsgBox('Waless is still open. Right-click its icon beside the clock, choose Quit, then try again.', mbError, MB_OK);
end;

{ Chats and the login stay unless the user says otherwise. }
procedure CurUninstallStepChanged(Step: TUninstallStep);
begin
  if (Step = usPostUninstall) and DirExists(ExpandConstant('{localappdata}\{#Name}')) then
    if SuppressibleMsgBox('Also delete your chats and login from this PC? If you do, remove Waless under Linked devices on your phone too.', mbConfirmation, MB_YESNO or MB_DEFBUTTON2, IDNO) = IDYES then
      DelTree(ExpandConstant('{localappdata}\{#Name}'), True, True, True);
end;
