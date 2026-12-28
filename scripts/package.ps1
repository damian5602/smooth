# Package the exact executable used for in-app updates.
$ErrorActionPreference = 'Stop'
$release = (Resolve-Path (Join-Path $PSScriptRoot '..\target\release')).Path
$exe = Join-Path $release 'smooth.exe'
$name = (& $exe --version | Out-String).Trim()
if ($name -notmatch '^Smooth (\d+\.\d+\.\d+)$') { throw "Unexpected version: $name" }
$dest = Join-Path $release "Smooth-$($Matches[1])-Setup.exe"
$stage = New-Item -ItemType Directory -Path (Join-Path $env:TEMP ("Smooth-" + [guid]::NewGuid().ToString('N')))
try {
    Copy-Item -LiteralPath $exe -Destination $stage.FullName
    # 0 preserves normal window display. 1 hides the modal first-run dialog.
    $sed = @"
[Version]
Class=IEXPRESS
SEDVersion=3
[Options]
PackagePurpose=InstallApp
ShowInstallProgramWindow=0
HideExtractAnimation=0
UseLongFileName=1
InsideCompressed=0
CAB_FixedSize=0
CAB_ResvCodeSigning=0
RebootMode=N
InstallPrompt=%InstallPrompt%
DisplayLicense=
FinishMessage=
TargetName=%TargetName%
FriendlyName=%FriendlyName%
AppLaunched=%AppLaunched%
PostInstallCmd=<None>
AdminQuietInstCmd=
UserQuietInstCmd=
SourceFiles=SourceFiles
[Strings]
InstallPrompt=Install $name from damian5602/smooth? Smooth will restart and keep your settings.
TargetName=$($stage.FullName)\Setup.exe
FriendlyName=$name - damian5602/smooth
AppLaunched=smooth.exe --install
FILE0="smooth.exe"
[SourceFiles]
SourceFiles0=$($stage.FullName)\
[SourceFiles0]
%FILE0%=
"@
    $spec = Join-Path $stage.FullName 'Smooth.sed'
    Set-Content -LiteralPath $spec -Value $sed -Encoding Default
    $proc = Start-Process -FilePath "$env:SystemRoot\System32\iexpress.exe" -ArgumentList '/N /Q Smooth.sed' -WorkingDirectory $stage.FullName -WindowStyle Hidden -PassThru -Wait
    if ($proc.ExitCode -ne 0) { throw "IExpress exited with $($proc.ExitCode)" }
    Copy-Item -LiteralPath (Join-Path $stage.FullName 'Setup.exe') -Destination $dest
    Get-FileHash -LiteralPath $dest
} finally {
    foreach ($file in 'smooth.exe','Smooth.sed','Setup.exe') {
        $path = Join-Path $stage.FullName $file
        if (Test-Path -LiteralPath $path) { Remove-Item -LiteralPath $path }
    }
    [System.IO.Directory]::Delete($stage.FullName)
}
