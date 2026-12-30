[Setup]
AppId=LumaPortable{#LumaVersion}
AppName=Luma
AppVersion={#LumaVersion}
VersionInfoVersion={#LumaVersion}.0.0
VersionInfoDescription=Luma 单文件体验版
DefaultDirName={localappdata}\LumaPortable\{#LumaVersion}
PrivilegesRequired=lowest
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
MinVersion=10.0.17763
Uninstallable=no
UsePreviousAppDir=no
DisableWelcomePage=yes
DisableDirPage=yes
DisableProgramGroupPage=yes
DisableReadyPage=yes
DisableFinishedPage=yes
DisableStartupPrompt=yes
ShowLanguageDialog=no
SetupIconFile=Luma-Setup.ico
OutputBaseFilename=Luma-Portable-x64
Compression=lzma2
SolidCompression=yes
CloseApplications=no
RestartApplications=no
SetupMutex=LumaPortable{#LumaVersion}
[Messages]
WizardInstalling=正在准备 Luma
InstallingLabel=正在展开体验所需的运行组件…
[Files]
#include "payload.iss"
[Run]
Filename: "{app}\Luma-Setup.exe"; WorkingDir: "{app}"; Flags: nowait skipifsilent
