#Requires -Version 7.0
param(
    [string]$Version = "",
    [string]$Target = "x86_64-pc-windows-msvc"
)

Set-StrictMode -Version Latest
$ErrorActionPreference = "Stop"

$RepoRoot = (Resolve-Path (Join-Path $PSScriptRoot "..")).Path
$CargoToml = Join-Path $RepoRoot "Cargo.toml"

if ([string]::IsNullOrWhiteSpace($Version)) {
    $inWorkspacePkg = $false
    foreach ($line in Get-Content $CargoToml) {
        if ($line -match '^\[workspace\.package\]') { $inWorkspacePkg = $true; continue }
        if ($line -match '^\[') { $inWorkspacePkg = $false; continue }
        if ($inWorkspacePkg -and $line -match '^version\s*=\s*"([^"]+)"') {
            $Version = $Matches[1]
            break
        }
    }
}
if ([string]::IsNullOrWhiteSpace($Version)) {
    throw "Failed to resolve [workspace.package] version from $CargoToml"
}

if ($Version -match '^(\d+\.\d+\.\d+)') {
    $SemverCore = $Matches[1]
} else {
    throw "Version '$Version' does not start with MAJOR.MINOR.PATCH"
}
$NumericVersion = "$SemverCore.0"

switch ($Target) {
    "x86_64-pc-windows-msvc" {
        $ArchName = "x86_64"
        $InnoArch = "x64compatible"
        $WixArch = "x64"
        $AppIdGuid = "{{8E6F2D9B-4C3A-4E1B-9F70-2D8A6B5C4E01}"
        $UpgradeCode = "4F2C8A1D-7E9B-4A36-8C52-1B9E0D3F7A01"
    }
    "aarch64-pc-windows-msvc" {
        $ArchName = "arm64"
        $InnoArch = "arm64"
        $WixArch = "arm64"
        $AppIdGuid = "{{8E6F2D9B-4C3A-4E1B-9F70-2D8A6B5C4E02}"
        $UpgradeCode = "4F2C8A1D-7E9B-4A36-8C52-1B9E0D3F7A02"
    }
    default {
        throw "Unsupported Windows target: $Target"
    }
}

$OutDir = Join-Path $RepoRoot "dist"
$StageDir = Join-Path $OutDir "gravbay-win-$ArchName"
New-Item -ItemType Directory -Force -Path $OutDir | Out-Null

Write-Host "Building gravbay release binary ($Target)..."
cargo build --release -p gravbay-app --target $Target --manifest-path $CargoToml
if ($LASTEXITCODE -ne 0) { throw "cargo build failed with exit code $LASTEXITCODE" }

$ExePath = Join-Path $RepoRoot "target\$Target\release\gravbay.exe"
$TempPfx = $null

function Invoke-OptionalSign([string]$FilePath) {
    if ([string]::IsNullOrWhiteSpace($env:WINDOWS_CERT_BASE64)) {
        return
    }
    if (-not $script:TempPfx) {
        $tmpRoot = if ($env:RUNNER_TEMP) { $env:RUNNER_TEMP } else { [IO.Path]::GetTempPath() }
        $script:TempPfx = Join-Path $tmpRoot "gravbay-sign.pfx"
        [IO.File]::WriteAllBytes($script:TempPfx, [Convert]::FromBase64String($env:WINDOWS_CERT_BASE64))
    }
    $signtool = Get-Command signtool.exe -ErrorAction SilentlyContinue
    if (-not $signtool) {
        $sdkBin = Get-ChildItem "${env:ProgramFiles(x86)}\Windows Kits\10\bin\*\x64\signtool.exe" -ErrorAction SilentlyContinue |
            Sort-Object FullName -Descending | Select-Object -First 1
        if ($sdkBin) { $signtool = $sdkBin.FullName }
    }
    if (-not $signtool) {
        Write-Warning "signtool.exe not found; leaving $FilePath unsigned."
        return
    }
    $tsUrl = if ($env:WINDOWS_TIMESTAMP_URL) { $env:WINDOWS_TIMESTAMP_URL } else { "http://timestamp.digicert.com" }
    & $signtool sign /f $script:TempPfx /p $env:WINDOWS_CERT_PASSWORD /fd SHA256 /tr $tsUrl /td SHA256 $FilePath
    if ($LASTEXITCODE -ne 0) { throw "signtool failed for $FilePath" }
}

try {
    Invoke-OptionalSign $ExePath

    # 1. Portable .zip
    if (Test-Path $StageDir) { Remove-Item -Recurse -Force $StageDir }
    New-Item -ItemType Directory -Force -Path $StageDir | Out-Null
    Copy-Item $ExePath (Join-Path $StageDir "gravbay.exe")
    Copy-Item (Join-Path $RepoRoot "assets\icons\gravbay.ico") (Join-Path $StageDir "gravbay.ico")
    Copy-Item (Join-Path $RepoRoot "LICENSE") (Join-Path $StageDir "LICENSE")
    Copy-Item (Join-Path $RepoRoot "NOTICE") (Join-Path $StageDir "NOTICE")
    $ZipPath = Join-Path $OutDir "gravbay-$Version-windows-$ArchName.zip"
    Compress-Archive -Path (Join-Path $StageDir "*") -DestinationPath $ZipPath -Force
    Write-Host "Done: $ZipPath"

    # 2. Inno Setup installer (.exe)
    $iscc = Get-Command iscc.exe -ErrorAction SilentlyContinue
    if (-not $iscc -and (Test-Path "${env:ProgramFiles(x86)}\Inno Setup 6\ISCC.exe")) {
        $iscc = "${env:ProgramFiles(x86)}\Inno Setup 6\ISCC.exe"
    }
    if ($iscc) {
        $IssPath = Join-Path $RepoRoot "packaging\windows\gravbay.iss"
        & $iscc "/DAppVersion=$Version" "/DNumericVersion=$NumericVersion" "/DArchName=$ArchName" `
            "/DInnoArch=$InnoArch" "/DAppIdGuid=$AppIdGuid" "/DExePath=$ExePath" `
            "/DRepoRoot=$RepoRoot" "/DOutDir=$OutDir" $IssPath
        if ($LASTEXITCODE -ne 0) { throw "iscc failed with exit code $LASTEXITCODE" }
        $SetupExe = Join-Path $OutDir "gravbay-$Version-windows-$ArchName-setup.exe"
        Invoke-OptionalSign $SetupExe
        Write-Host "Done: $SetupExe"
    } else {
        Write-Warning "iscc.exe not found; skipping Inno Setup .exe installer."
    }

    # 3. WiX v4 installer (.msi)
    $wix = Get-Command wix.exe -ErrorAction SilentlyContinue
    if ($wix) {
        $WxsPath = Join-Path $RepoRoot "packaging\windows\gravbay.wxs"
        $MsiPath = Join-Path $OutDir "gravbay-$Version-windows-$ArchName.msi"
        & $wix build $WxsPath -arch $WixArch `
            -d "Version=$SemverCore" `
            -d "UpgradeCode=$UpgradeCode" `
            -d "ExePath=$ExePath" `
            -d "IconPath=$(Join-Path $RepoRoot 'assets\icons\gravbay.ico')" `
            -d "LicensePath=$(Join-Path $RepoRoot 'LICENSE')" `
            -d "NoticePath=$(Join-Path $RepoRoot 'NOTICE')" `
            -out $MsiPath
        if ($LASTEXITCODE -ne 0) { throw "wix build failed with exit code $LASTEXITCODE" }
        Invoke-OptionalSign $MsiPath
        Write-Host "Done: $MsiPath"
    } else {
        Write-Warning "wix.exe not found; skipping WiX .msi installer."
    }
} finally {
    if (Test-Path $StageDir) { Remove-Item -Recurse -Force $StageDir }
    if ($TempPfx -and (Test-Path $TempPfx)) { Remove-Item -Force $TempPfx }
}
