param(
    [string]$Compiler = $env:WREN_CSC,
    [string]$OutputDirectory = (Join-Path $PSScriptRoot 'dist'),
    [switch]$Release,
    [string]$SigningThumbprint = $env:WREN_SIGNING_THUMBPRINT
)
$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest
if (-not $Compiler) {
    $vswhere = Join-Path ${env:ProgramFiles(x86)} 'Microsoft Visual Studio/Installer/vswhere.exe'
    if (Test-Path -LiteralPath $vswhere) {
        $installation = & $vswhere -latest -products '*' -requires Microsoft.Component.MSBuild -property installationPath
        if ($installation) { $Compiler = Join-Path $installation 'MSBuild/Current/Bin/Roslyn/csc.exe' }
    }
}
if (-not $Compiler -or -not (Test-Path -LiteralPath $Compiler)) { throw 'Roslyn csc.exe is required. Install Visual Studio Build Tools or pass -Compiler <path>. No tools are installed by this script.' }
if ($Release -and -not $SigningThumbprint) { throw 'Release builds require -SigningThumbprint for a trusted code-signing certificate in Cert:/CurrentUser/My.' }
$fx = Join-Path $env:WINDIR 'Microsoft.NET/Framework64/v4.0.30319'
$wpf = Join-Path $fx 'WPF'
$speech = Join-Path $env:WINDIR 'Microsoft.NET/assembly/GAC_MSIL/System.Speech/v4.0_4.0.0.0__31bf3856ad364e35/System.Speech.dll'
$references = @('System.dll','System.Core.dll','System.Drawing.dll','System.Windows.Forms.dll','System.Web.Extensions.dll','Microsoft.CSharp.dll') | ForEach-Object { '/r:' + (Join-Path $fx $_) }
$references += @('UIAutomationClient.dll','UIAutomationTypes.dll','WindowsBase.dll') | ForEach-Object { '/r:' + (Join-Path $wpf $_) }
$references += '/r:' + $speech
$assets = Join-Path $PSScriptRoot '../assets'
$source = Join-Path $PSScriptRoot 'native-win'
# Build into a fresh directory. Existing distributions survive compiler or signing failures.
$stage = Join-Path $PSScriptRoot ('.test-output/build-' + [Guid]::NewGuid().ToString('N'))
New-Item -ItemType Directory -Force -Path (Join-Path $stage 'bin') | Out-Null
$common = @('CoreModels.cs','FormattingEngine.cs','NativeServices.cs','RuntimeServices.cs','CliProgram.cs') | ForEach-Object { Join-Path $source $_ }
function Compile-Wren([string[]]$CompileArguments) {
    & $Compiler /nologo /platform:x64 /optimize+ @references @CompileArguments
    if ($LASTEXITCODE -ne 0) { throw "C# compilation failed with exit code $LASTEXITCODE. Previous dist was preserved. Staging: $stage" }
}
function Sign-Wren([string]$Path) {
    if (-not $Release) { return }
    $certificate = Get-Item -LiteralPath "Cert:/CurrentUser/My/$SigningThumbprint"
    $signature = Set-AuthenticodeSignature -FilePath $Path -Certificate $certificate -HashAlgorithm SHA256 -TimestampServer 'http://timestamp.digicert.com'
    if ($signature.Status -ne 'Valid') { throw "Signing failed for ${Path}: $($signature.StatusMessage)" }
}
$resources = @('AppIcon.ico','AppIcon.png','MenuBarBird.png') | ForEach-Object { '/resource:' + (Join-Path $assets $_) + ',' + $_ }
$resources += '/resource:' + (Join-Path $assets 'Fonts/Geist.ttf') + ',Geist.ttf'
$resources += '/resource:' + (Join-Path $assets 'Fonts/DMSerifDisplay-Regular.ttf') + ',DMSerifDisplay-Regular.ttf'
Compile-Wren (@('/target:winexe','/main:WrenWindows.Program',"/out:$stage/Wren.exe",('/win32icon:' + (Join-Path $assets 'AppIcon.ico'))) + $resources + $common + @('HudAndOverlays.cs','SettingsAndOnboardingWindow.cs','Program.cs' | ForEach-Object { Join-Path $source $_ }))
Sign-Wren (Join-Path $stage 'Wren.exe')
Compile-Wren (@('/target:exe','/main:WrenWindows.CliProgram',"/out:$stage/bin/wren.exe") + $common)
Sign-Wren (Join-Path $stage 'bin/wren.exe')
Copy-Item -LiteralPath (Join-Path $stage 'bin/wren.exe') -Destination (Join-Path $stage 'wren-cli.exe')
# Embed only signed payloads in signed release installers. The unused HTML prototype is not packaged.
Compile-Wren @('/target:winexe','/main:WrenSetup.SetupProgram',"/out:$stage/Wren-Setup-1.7.5.exe",('/win32icon:' + (Join-Path $assets 'AppIcon.ico')),"/resource:$stage/Wren.exe,Wren.exe","/resource:$stage/bin/wren.exe,wren.exe",('/resource:' + (Join-Path $assets 'AppIcon.ico') + ',AppIcon.ico'),('/resource:' + (Join-Path $assets 'AppIcon.png') + ',AppIcon.png'),(Join-Path $source 'SetupInstaller.cs'))
Sign-Wren (Join-Path $stage 'Wren-Setup-1.7.5.exe')
Copy-Item -LiteralPath (Join-Path $stage 'Wren.exe') -Destination (Join-Path $stage 'Wren-1.7.5-Portable.exe')
$destination = [IO.Path]::GetFullPath($OutputDirectory)
if (Test-Path -LiteralPath $destination) { throw "Output exists: $destination. Select a new -OutputDirectory; existing releases are never deleted or overwritten." }
New-Item -ItemType Directory -Force -Path (Split-Path -Parent $destination) | Out-Null
Move-Item -LiteralPath $stage -Destination $destination
if (-not $Release) { Write-Warning 'Development build is unsigned. Do not publish it as a production release.' }
Get-ChildItem -LiteralPath $destination -Recurse -File | Get-FileHash -Algorithm SHA256
