$ErrorActionPreference = 'Stop'
Set-Location $PSScriptRoot
$sdk = "$env:LOCALAPPDATA\Android\Sdk"
$b = "$sdk\build-tools\36.0.0"
$jar = "$sdk\platforms\android-36\android.jar"
$env:JAVA_HOME = Split-Path (Split-Path (Get-Command javac.exe).Source)
$out = "$PSScriptRoot\..\target\dhu-test"
New-Item -ItemType Directory -Force "$out\classes" | Out-Null
function Invoke-BuildStep { $exe,$params = $args; & $exe @params; if ($LASTEXITCODE) {throw "$exe failed"} }
Invoke-BuildStep javac -encoding UTF-8 --release 17 -classpath $jar -d "$out\classes" Main.java Probe.java Panel.java
Invoke-BuildStep jar cf "$out\classes.jar" -C "$out\classes" .
Invoke-BuildStep "$b\d8.bat" --lib $jar --min-api 33 --output $out "$out\classes.jar"
Invoke-BuildStep "$b\aapt2.exe" compile --dir res -o "$out\res.zip"
Invoke-BuildStep "$b\aapt2.exe" link -I $jar --manifest AndroidManifest.xml -o "$out\raw.apk" "$out\res.zip"
Invoke-BuildStep jar uf "$out\raw.apk" -C $out classes.dex
Invoke-BuildStep "$b\zipalign.exe" -f 4 "$out\raw.apk" "$out\aligned.apk"
Invoke-BuildStep "$b\apksigner.bat" sign --ks "$HOME\.android\debug.keystore" --ks-pass pass:android --out "$out\dhu-test.apk" "$out\aligned.apk"
Invoke-BuildStep "$b\apksigner.bat" verify "$out\dhu-test.apk"
