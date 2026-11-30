# Publishes the browser version to https://mtgjim.com/edh/ (HostGator):
#   1. release-builds it with Trunk into a temporary folder (relative paths,
#      so it works from a subfolder; .\dist and index.html are left alone)
#   2. adds the server (.\api: accounts and saved decks, PHP), which has to
#      go up every time because the whole edh folder is swapped
#   3. uploads it with ..\hostgator-publish.ps1, which swaps it in and checks
#      the live files match
#   4. asks the live server who's signed in, to check the PHP runs and can
#      reach its database
#
#   .\publish-hostgator.ps1
#
# Needs: trunk (cargo install trunk) and the wasm32-unknown-unknown target.
# The server's settings (database login, Discord and Google keys) are in
# ~/edh-config.php on HostGator, outside the site, and never uploaded.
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
    Copy-Item (Join-Path $PSScriptRoot "api") (Join-Path $out "api") -Recurse
    if (-not (Test-Path (Join-Path $out "api\.htaccess"))) { throw "api\.htaccess didn't get copied." }
    & (Join-Path $PSScriptRoot "..\hostgator-publish.ps1") -Site $out -Name edh -HtAccess (Join-Path $PSScriptRoot "hostgator.htaccess")
    if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
    $me = Invoke-RestMethod "https://mtgjim.com/edh/api/?a=me" -Headers @{ "Cache-Control" = "no-cache" }
    if ($null -eq $me.providers) { throw "The server (api/) didn't answer as expected." }
    Write-Host "Server OK; sign-in with: $($me.providers -join ', ')" -ForegroundColor Green
    exit 0
}
finally { Remove-Item -Recurse -Force $out -ErrorAction SilentlyContinue }
