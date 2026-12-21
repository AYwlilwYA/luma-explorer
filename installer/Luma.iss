[Setup]
AppId=LumaDesktopR266
AppName=Luma 桌面
AppVerName=Luma 桌面
AppVersion=266.75
AppPublisher=Luma
VersionInfoVersion=266.75.0.0
VersionInfoDescription=Luma 桌面安装程序
DefaultDirName={localappdata}\Programs\Luma-r266
PrivilegesRequired=lowest
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
MinVersion=10.0.17763
UsePreviousAppDir=no
DisableWelcomePage=yes
DisableDirPage=yes
DisableProgramGroupPage=yes
DisableReadyPage=yes
SetupIconFile=Luma-Setup.ico
DisableFinishedPage=yes
DisableStartupPrompt=yes
ShowLanguageDialog=no
WizardStyle=modern dynamic
OutputBaseFilename=Luma-Setup-x64
Compression=lzma2
SolidCompression=yes
CloseApplications=no
RestartApplications=no
UninstallDisplayName=Luma 桌面
UninstallDisplayIcon={app}\Luma-Setup.exe
SetupMutex=LumaDesktopR266Setup
AllowNoIcons=no

[Messages]
SetupAppTitle=Luma 安装
SetupWindowTitle=安装 %1
WizardReady=欢迎使用 Luma
ReadyLabel1=只为当前用户安装。安装完成后，自动开始 15 分钟桌面体验。
ReadyLabel2a=点击「安装并体验」即可开始。
ReadyLabel2b=点击「安装并体验」即可开始。
ButtonInstall=安装并体验(&I)
ButtonCancel=取消
ButtonBack=返回(&B)
ButtonNext=继续(&N)
WizardInstalling=正在安装 Luma
InstallingLabel=正在为你准备桌面体验，请稍候。
StatusCreateDirs=正在创建程序目录…
StatusExtractFiles=正在复制程序…
StatusCreateIcons=正在添加开始菜单入口…
StatusCreateRegistryEntries=正在注册卸载入口…
StatusSavingUninstall=正在保存卸载信息…
StatusRunProgram=正在启动体验…
StatusRollback=正在撤销安装…
ExitSetupTitle=取消安装
ExitSetupMessage=确定要取消本次安装吗？
UninstallAppTitle=卸载 Luma
UninstallAppFullTitle=卸载 %1
ConfirmUninstall=要退出桌面体验并卸载 %1 吗？%n%n将移除程序和快捷方式，恢复此版本管理的终端和文件夹关联。保留你的个人设置。
WizardUninstalling=正在卸载
UninstallStatusLabel=正在移除 %1，请稍候。
StatusUninstalling=正在卸载 %1…
UninstalledAll=已卸载 %1。你的个人设置已保留。
UninstalledMost=%1 的部分文件仍被占用。请关闭相关应用后检查安装目录。

[Files]
#include "payload.iss"

[Icons]
Name: "{userprograms}\Luma 截图"; Filename: "{app}\luma-snip.exe"; WorkingDir: "{app}"
Name: "{userprograms}\Luma 桌面"; Filename: "{app}\Luma-Setup.exe"; WorkingDir: "{app}"
Name: "{userprograms}\卸载 Luma 桌面"; Filename: "{uninstallexe}"

[Run]
Filename: "{app}\Luma-Setup.exe"; Parameters: "--after-install"; WorkingDir: "{app}"; Flags: nowait skipifsilent

[Code]
function InitializeSetup(): Boolean;
var
  Code: Integer;
begin
  Result := WizardSilent;
  if Result then exit;
  ExtractTemporaryFile('vcruntime140.dll');
  ExtractTemporaryFile('vcruntime140_1.dll');
  ExtractTemporaryFile('Luma-Setup.exe');
  if Exec(ExpandConstant('{tmp}\Luma-Setup.exe'), '--install-prompt',
    ExpandConstant('{tmp}'), SW_SHOW, ewWaitUntilTerminated, Code) then
    Result := Code = 41
  else
    MsgBox('无法打开 Luma 安装界面。', mbError, MB_OK);
end;

procedure CurPageChanged(CurPageID: Integer);
begin
  if (CurPageID = wpReady) and not WizardSilent then
    PostMessage(WizardForm.NextButton.Handle, $00F5, 0, 0);
end;

function PrepareToInstall(var NeedsRestart: Boolean): String;
begin
  Result := '';
  if CompareText(ExpandConstant('{app}'), ExpandConstant('{localappdata}\Programs\Luma-r266')) <> 0 then
    Result := '请使用当前用户的默认安装位置。'
  else if DirExists(ExpandConstant('{app}')) or
          FileExists(ExpandConstant('{userprograms}\Luma 截图.lnk')) or
          FileExists(ExpandConstant('{userprograms}\Luma 桌面.lnk')) or
          FileExists(ExpandConstant('{userprograms}\卸载 Luma 桌面.lnk')) then
    Result := '检测到已有的 Luma 安装或快捷方式。请先从开始菜单打开 Luma，或卸载原版本后重试。';
end;

procedure CurUninstallStepChanged(CurUninstallStep: TUninstallStep);
var
  Code: Integer;
  Hint: String;
begin
  if CurUninstallStep = usUninstall then begin
    if not Exec(ExpandConstant('{app}\Luma-Setup.exe'), '--prepare-uninstall',
      ExpandConstant('{app}'), SW_HIDE, ewWaitUntilTerminated, Code) then Code := 1;
    Log(Format('Luma cleanup result=%d', [Code]));
    if Code <> 0 then begin
      case Code of
        2: Hint := '请先保存工作并关闭 Luma 应用和终端，再重新卸载。';
        3: Hint := '无法安全恢复接管设置。请先检查 Luma 的系统接管页，再重新卸载。';
      else
        Hint := '无法检查桌面恢复状态，请检查安装文件是否完整。';
      end;
      SuppressibleMsgBox('卸载已暂停。' + #13#10 + Hint, mbError, MB_OK, IDOK);
      Abort;
    end;
  end;
end;

