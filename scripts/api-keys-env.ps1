# Turns the API_KEYS secret into the SHAREX_* variables the uploaders read with option_env! at compile time, for the
# later steps of a GitHub Actions job (through GITHUB_ENV). The secret is the C# ShareX APIKeysLocal.cs, one
# `public static readonly string Name = "value";` line per key; `SHAREX_NAME=value` lines work too. Keys the Rust
# build has no use for are skipped, and an empty or missing secret sets nothing.

$ErrorActionPreference = 'Stop'

$names = [ordered]@{
    ImageShackKey          = 'SHAREX_IMAGESHACK_KEY'
    PastebinKey            = 'SHAREX_PASTEBIN_KEY'
    Paste_eeApplicationKey = 'SHAREX_PASTE_EE_KEY'
    SendSpaceKey           = 'SHAREX_SENDSPACE_KEY'
    MediaFireAppId         = 'SHAREX_MEDIAFIRE_APP_ID'
    MediaFireApiKey        = 'SHAREX_MEDIAFIRE_API_KEY'
}

if (-not $env:API_KEYS) {
    Write-Host 'API_KEYS is not set; building without API keys.'
    exit 0
}
if (-not $env:GITHUB_ENV) {
    throw 'GITHUB_ENV is not set.'
}

$pattern = '^\s*(?:public\s+)?(?:static\s+)?(?:readonly\s+)?(?:string\s+)?(\w+)\s*=\s*"?([^"\r\n]*?)"?\s*;?\s*$'
$set = [System.Collections.Generic.List[string]]::new()
foreach ($line in $env:API_KEYS -split "`r?`n") {
    if ($line -notmatch $pattern) { continue }
    $name, $value = $Matches[1], $Matches[2]
    $variable = if ($names.Contains($name)) { $names[$name] } elseif ($names.Values -contains $name) { $name }
    if (-not $variable -or -not $value) { continue }
    Write-Host "::add-mask::$value"
    Add-Content -Path $env:GITHUB_ENV -Value "$variable=$value" -Encoding utf8
    $set.Add($variable)
}

Write-Host "API keys set: $(if ($set.Count) { $set -join ', ' } else { 'none' })"
