# Publishes the browser version to https://mtgjim.com/edh/ (HostGator) over
# SSH, from GitHub Actions' build. Nothing is built on this PC.
#
#   1. downloads the newest successful "edh-web" build of main (gh)
#   2. sends it to HostGator and, in the same SSH login (one passphrase):
#      unpacks it into edh-new, checks it has the app and api/, swaps it in
#      (edh -> edh-old, edh-new -> edh), asks the live api/ who's signed in,
#      and if that fails puts the old folder back
#   3. removes edh-old once the new one answers (it would be publicly
#      reachable and share the database)
#
#   .\publish-ssh.ps1                 # newest build of main
#   .\publish-ssh.ps1 -Run 123456789  # a particular Actions run
#   .\publish-ssh.ps1 -Zip C:\path\edh-web.zip
#
# Needs: gh (signed in), and this PC's SSH key authorized for the HostGator
# account (portal: Hosting > My Plans > SSH Keys). You type the key's
# passphrase once. The server's settings (~/edh-config.php) are never touched.
param(
    [string]$Server = "coppepub@192.185.48.190",
    [string]$Run,
    [string]$Zip
)
$ErrorActionPreference = "Stop"
Set-Location $PSScriptRoot
$work = Join-Path ([IO.Path]::GetTempPath()) "edh-publish-$(Get-Random)"
New-Item -ItemType Directory $work | Out-Null
try {
    if (-not $Zip) {
        if (-not $Run) {
            $Run = gh run list --workflow check.yml --branch main --status success --limit 1 --json databaseId --jq ".[0].databaseId"
            if (-not $Run) { throw "No successful build of main found on GitHub Actions." }
        }
        # (PowerShell 5.1 drops quotes inside arguments to programs, so no
        # jq expressions with strings in them.)
        $sha = gh run view $Run --json headSha --jq .headSha
        Write-Host "Build: run $Run (commit $("$sha".Substring(0, [Math]::Min(7, "$sha".Length))))"
        Write-Host "When asked, type your key's passphrase straight away: the server only waits a short while." -ForegroundColor Yellow
        gh run download $Run -n edh-web -D $work
        if ($LASTEXITCODE -ne 0) { throw "Couldn't download the edh-web build of run $Run." }
        $Zip = Join-Path $work "edh-web.zip"
    }
    if (-not (Test-Path $Zip)) { throw "No zip at $Zip." }

    # Runs on HostGator, reading the zip from standard input. Unix line
    # endings: bash would choke on Windows ones.
    $remote = @'
set -e
cd ~/public_html/website_3deb288c
cat > ~/edh-upload.zip
rm -rf edh-new && mkdir edh-new
if command -v unzip >/dev/null; then unzip -q ~/edh-upload.zip -d edh-new
else python3 -m zipfile -e ~/edh-upload.zip edh-new; fi
rm -f ~/edh-upload.zip
test -f edh-new/index.html && test -f edh-new/api/index.php && test -f edh-new/.htaccess && ls edh-new/*.wasm >/dev/null \
  || { echo "The build is missing files; nothing changed."; rm -rf edh-new; exit 1; }
rm -rf edh-old
mv edh edh-old
mv edh-new edh
echo "Swapped in. Checking the live server..."
if curl -fsS -H 'Cache-Control: no-cache' 'https://mtgjim.com/edh/api/?a=me' | grep -q providers \
   && curl -fsS 'https://mtgjim.com/edh/' | grep -q '\.wasm'; then
  rm -rf edh-old
  echo "PUBLISHED-OK"
else
  echo "The new version didn't answer properly; putting the old one back."
  mv edh edh-failed && mv edh-old edh
  exit 1
fi
'@ -replace "`r`n", "`n"
    $script = Join-Path $work "remote.sh"
    [IO.File]::WriteAllText($script, $remote)

    # One login does it all: the script travels in the command (base64, so
    # no quoting trouble), the zip as standard input. cmd's < sends the zip
    # byte for byte, which PowerShell 5.1's pipes can't.
    $b64 = [Convert]::ToBase64String([IO.File]::ReadAllBytes($script))
    cmd /c "ssh $Server ""echo $b64 | base64 -d > ~/.edh-publish.sh && bash ~/.edh-publish.sh; s=`$?; rm -f ~/.edh-publish.sh; exit `$s"" < ""$Zip"""
    if ($LASTEXITCODE -ne 0) { throw "Publishing failed (see above). The live site was left as it was, or put back." }
    Write-Host "Live: https://mtgjim.com/edh/" -ForegroundColor Green
    exit 0
}
finally { Remove-Item -Recurse -Force $work -ErrorAction SilentlyContinue }
