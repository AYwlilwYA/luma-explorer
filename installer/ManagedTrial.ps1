[CmdletBinding()]
param(
    [Parameter(Mandatory=$true)][ValidateSet('Status','Trial','Restore')][string]$Action,
    [Parameter(Mandatory=$true)][ValidatePattern('^S-1-5-21-(\d+-){3}\d+$')][string]$AccountSid,
    [ValidateRange(30,900)][int]$LoginTimeoutSeconds=180
)
$ErrorActionPreference='Stop'
if(![Environment]::Is64BitProcess -or ![Security.Principal.WindowsIdentity]::GetCurrent().IsSystem){
    throw 'Use the x64 device management context'
}
$root=Join-Path ([Environment]::GetFolderPath('ProgramFiles')) 'Luma'
$watch=Join-Path $root 'shell-watchdog.exe'
$account=@(Get-CimInstance Win32_UserAccount -Filter "LocalAccount=True AND SID='$AccountSid'")
if($account.Count -ne 1){throw 'Unknown local account'}
$name=[Security.SecurityElement]::Escape($account[0].Name)
$program=[Security.SecurityElement]::Escape(('"{0}" --shell-launcher-session' -f $watch))
$profile='{7816BAC3-AADB-43BE-AF56-6C4ED64083CB}'
$xml=@"
<ShellLauncherConfiguration xmlns="http://schemas.microsoft.com/ShellLauncher/2018/Configuration" xmlns:V2="http://schemas.microsoft.com/ShellLauncher/2019/Configuration">
 <Profiles>
  <DefaultProfile><Shell Shell="%SystemRoot%\explorer.exe" /></DefaultProfile>
  <Profile Id="$profile">
   <Shell Shell="$program" V2:AppType="Desktop" V2:AllAppsFullScreen="false"><DefaultAction Action="DoNothing" /></Shell>
  </Profile>
 </Profiles>
 <Configs><Config><Account Name="$name"/><Profile Id="$profile"/></Config></Configs>
</ShellLauncherConfiguration>
"@
function Read-Assignment {
    $items=@(Get-CimInstance -Namespace root\cimv2\mdm\dmmap -ClassName MDM_AssignedAccess)
    if($items.Count -ne 1 -or $items[0].Configuration -or $items[0].KioskModeApp){throw 'Conflicting assigned access'}
    return $items[0]
}
function Get-AssignmentKind($item){
    if(!$item.ShellLauncher){return 'empty'}
    $current=$item.ShellLauncher
    if($current.StartsWith('&lt;')){$current=[Net.WebUtility]::HtmlDecode($current)}
    if($current.Replace("`r`n","`n") -ceq $xml.Replace("`r`n","`n")){return 'owned'}
    return 'foreign'
}
function Get-LogonShell {
    return (Get-ItemProperty -LiteralPath 'HKLM:\SOFTWARE\Microsoft\Windows NT\CurrentVersion\Winlogon' -Name Shell).Shell
}
function Wait-Assignment([string]$kind,[string]$shell){
    for($i=0;$i -lt 30;$i++){
        if((Get-AssignmentKind (Read-Assignment)) -eq $kind -and (Get-LogonShell) -ieq $shell){return}
        Start-Sleep -Milliseconds 400
    }
    throw "Unable to confirm $kind and $shell"
}
function Restore-Assignment {
    $item=Read-Assignment
    switch(Get-AssignmentKind $item){
        'empty' { Wait-Assignment 'empty' 'explorer.exe'; 'already-native'; return }
        'owned' {
            if((Get-LogonShell) -notin 'customshellhost.exe','explorer.exe'){throw 'Logon shell changed'}
            $item.ShellLauncher=$null
            Set-CimInstance -CimInstance $item
            Wait-Assignment 'empty' 'explorer.exe'
            'native-next-logon'
        }
        default {throw 'Policy changed, left untouched'}
    }
}
if($Action -eq 'Status'){
    "assignment=$(Get-AssignmentKind (Read-Assignment)) shell=$(Get-LogonShell)"
    return
}
if($Action -eq 'Restore'){Restore-Assignment;return}
if($account[0].Disabled -or (Get-LogonShell) -ine 'explorer.exe'){throw 'Native desktop or local account unavailable'}
foreach($file in $root,$watch,"$root\shell-host.exe","$root\tray-bridge.exe"){
    if((Get-Item -LiteralPath $file).Attributes -band [IO.FileAttributes]::ReparsePoint){throw 'Unexpected deployment link'}
}
if((Get-WindowsOptionalFeature -Online -FeatureName Client-EmbeddedShellLauncher).State -ne 'Enabled'){throw 'Shell Launcher must already be enabled'}
if(Get-Process CustomShellHost,shell-watchdog,shell-host -ErrorAction SilentlyContinue){throw 'Existing managed session'}
$item=Read-Assignment
if((Get-AssignmentKind $item) -ne 'empty'){throw 'Existing policy'}
$item.ShellLauncher=[Net.WebUtility]::HtmlEncode($xml)
try {
    Set-CimInstance -CimInstance $item
    Wait-Assignment 'owned' 'customshellhost.exe'
    'ready-for-logon'
    $timer=[Diagnostics.Stopwatch]::StartNew()
    while($timer.Elapsed.TotalSeconds -lt $LoginTimeoutSeconds){
        Start-Sleep -Seconds 1
        foreach($p in Get-CimInstance Win32_Process -Filter "Name='CustomShellHost.exe'"){
            if($p.SessionId -eq 0 -or $p.ExecutablePath -ine "$env:SystemRoot\System32\CustomShellHost.exe"){continue}
            if((Invoke-CimMethod -InputObject $p -MethodName GetOwnerSid).Sid -ne $AccountSid){continue}
            'session-observed'
            return
        }
    }
    throw 'Trial sign-in deadline expired'
} finally {
    Restore-Assignment
}
