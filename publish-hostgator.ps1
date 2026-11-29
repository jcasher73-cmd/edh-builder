# Publishes the browser version to https://mtgjim.com/edh/ (HostGator):
#   1. release-builds it with Trunk into a temporary folder (relative paths,
#      so it works from a subfolder; .\dist and index.html are left alone)
#   2. uploads it with ..\hostgator-publish.ps1, which swaps it in and checks
#      the live files match
#
#   .\publish-hostgator.ps1
#
# Needs: trunk (cargo install trunk) and the wasm32-unknown-unknown target.
$ErrorActionPreference = "Stop"
Set-Location $PSScriptRoot
$out = Join-Path ([IO.Path]::GetTempPath()) "edh-web-$(Get-Random)"
try {
    trunk build --release --public-url ./ --dist $out
    if ($LASTEXITCODE -ne 0) { throw "trunk build failed (see above)." }
    Remove-Item (Join-Path $out ".trunk-lock") -ErrorAction SilentlyContinue
    if (Select-String -Path (Join-Path $out "index.html") -Pattern "TRUNK_ADDRESS" -Quiet) {
        throw "The build contains Trunk's live-reload script; refusing to publish a dev build."
    }
    & (Join-Path $PSScriptRoot "..\hostgator-publish.ps1") -Site $out -Name edh -HtAccess (Join-Path $PSScriptRoot "hostgator.htaccess")
    exit $LASTEXITCODE
}
finally { Remove-Item -Recurse -Force $out -ErrorAction SilentlyContinue }
