param(
    [string]$Out = "$PSScriptRoot\..\dist",
    [string]$Target = "$PSScriptRoot\..\target",
    [string]$Compiler = "${env:ProgramFiles(x86)}\Inno Setup 6\ISCC.exe",
    [switch]$Offline
)
$ErrorActionPreference='Stop'
$Out=[IO.Path]::GetFullPath($Out, $PWD.Path)
$Target=[IO.Path]::GetFullPath($Target, $PWD.Path)
[IO.Directory]::CreateDirectory($Out) | Out-Null
Push-Location "$PSScriptRoot\.."
try {
    $extra = @()
    if ($Offline) { $extra += '--offline' }
    & cargo build --release --locked --target-dir $Target --workspace -j 4 @extra *> "$Out\build.log"
    if ($LASTEXITCODE) {Get-Content "$Out\build.log" -Tail 80; throw 'Cargo build failed'}
    $files=[ordered]@{}
    $inputs=@{
        'conpty.dll'='vendor/conpty-x64/conpty.dll'
        'OpenConsole.exe'='vendor/conpty-x64/OpenConsole.exe'
        'LICENSE-ConPTY.txt'='vendor/conpty-x64/LICENSE-ConPTY.txt'
        'LICENSE-JetBrainsMono.txt'='vendor/jetbrains-mono/OFL.txt'
        'LICENSE-vt100.txt'='vendor/vt100/LICENSE'
        'LICENSE-Windows-Terminal.txt'='docs/LICENSE-Windows-Terminal.txt'
    }
    foreach ($line in Get-Content "$PSScriptRoot\runtime.sha256") {
        $hash,$path=$line -split '  ',2
        $inputPath = if ($path -match '^preview-runtime/(.+)$') {
            "runtime/preview/win-x64/$($Matches[1])"
        } else { $inputs[$path] }
        $src=(Get-Item -LiteralPath $inputPath).FullName
        if ((Get-FileHash -LiteralPath $src).Hash -ne $hash) {throw "Mismatch $path"}
        $files.Add($path,$src)
    }
    if ($files.Count -ne 28) {throw 'Runtime manifest incomplete'}
    $apps=Get-ChildItem "$PSScriptRoot\..\assets\icons\*.ico"
    if ($apps.Count -ne 11) {throw 'Icon set incomplete'}
    foreach ($app in $apps) {
        $exe=$app.BaseName+'.exe'
        $files.Add($exe,(Get-Item -LiteralPath "$Target\release\$exe").FullName)
    }
    $handoff=Join-Path $Target 'handoff-x64'
    & "$PSScriptRoot\..\apps\luma-terminal\handoff\build.cmd" $handoff *> "$Out\handoff.log"
    if ($LASTEXITCODE) {Get-Content "$Out\handoff.log" -Tail 40; throw 'Handoff build failed'}
    $files.Add('luma-handoff.dll',(Get-Item -LiteralPath "$handoff\luma-handoff.dll").FullName)
    Copy-Item "$PSScriptRoot\..\assets\icons\Luma-Setup.ico" "$Out\Luma-Setup.ico"
    $vs=& "${env:ProgramFiles(x86)}\Microsoft Visual Studio\Installer\vswhere.exe" -latest -products '*' -requires Microsoft.VisualStudio.Component.VC.Tools.x86.x64 -property installationPath
    if (!$vs) {throw 'MSVC x64 tools missing'}
    $crt=Get-ChildItem "$vs\VC\Redist\MSVC\*\x64\Microsoft.VC*.CRT" -Directory |
        Where-Object { $_.Parent.Parent.Name -as [version] } |
        Sort-Object { [version]$_.Parent.Parent.Name } -Descending |
        Select-Object -First 1 -ExpandProperty FullName
    if (!$crt) {throw 'MSVC x64 CRT missing'}

    foreach ($f in 'vcruntime140.dll','vcruntime140_1.dll') {
        $files.Add($f,(Get-Item -LiteralPath "$crt\$f").FullName)
    }
    $first=@('vcruntime140.dll','vcruntime140_1.dll','Luma-Setup.exe')
    $entries=foreach ($item in ($files.GetEnumerator() | Sort-Object {if($first -contains $_.Key){ $first.IndexOf($_.Key) } else {3}} -Stable)) {
        $relative=$item.Key.Replace('/','\')
        $dir=[IO.Path]::GetDirectoryName($relative)
        if ($dir) {$dir='\'+$dir}
        $name=[IO.Path]::GetFileName($relative)
        'Source: "'+$item.Value+'"; DestDir: "{app}'+$dir+'"; DestName: "'+$name+'"; Flags: ignoreversion'
    }
    $entries|Set-Content -Encoding utf8BOM "$Out\payload.iss"
    Get-Content -Encoding utf8 "$PSScriptRoot\Luma.iss"|Set-Content -Encoding utf8BOM "$Out\Luma.iss"
    $files.GetEnumerator()|ForEach-Object { (Get-FileHash $_.Value).Hash+'  '+$_.Key }|Set-Content -Encoding ascii "$Out\payload.sha256"
    & $Compiler "/O$Out" "$Out\Luma.iss" *> "$Out\installer.log"
    if ($LASTEXITCODE) {Get-Content "$Out\installer.log" -Tail 8;throw 'Inno compile failed'}
    $package=Get-Item "$Out\Luma-Setup-x64.exe"
    $version = (Select-String '^AppVersion=(.+)$' "$Out\Luma.iss").Matches.Groups[1].Value
    if ($version -notmatch '^\d+\.\d+$') {throw 'Invalid package version'}
    Get-Content -Encoding utf8 "$PSScriptRoot\Portable.iss"|Set-Content -Encoding utf8BOM "$Out\Portable.iss"
    & $Compiler "/O$Out" "/DLumaVersion=$version" "$Out\Portable.iss" *> "$Out\portable.log"
    if ($LASTEXITCODE) {Get-Content "$Out\portable.log" -Tail 8;throw 'Portable compile failed'}
    $artifacts = @($package, (Get-Item "$Out\Luma-Portable-x64.exe"), (Get-Item "$Out\payload.sha256"))
    foreach ($app in $apps) {
        $name = $app.BaseName+'.exe'
        Copy-Item -LiteralPath $files[$name] -Destination "$Out\$name"
        $artifacts += Get-Item "$Out\$name"
    }
    $artifacts | ForEach-Object { (Get-FileHash $_.FullName).Hash+'  '+$_.Name } | Set-Content -Encoding ascii "$Out\SHA256SUMS.txt"
    $artifacts | Select-Object Name,Length
} finally { Pop-Location }

