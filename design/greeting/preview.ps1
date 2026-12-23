$ErrorActionPreference='Stop'
Push-Location "$PSScriptRoot/../.."
try {
New-Item -Force -Type Directory target | Out-Null
[IO.File]::WriteAllText("$pwd/target/demo.rs",[IO.File]::ReadAllText("$pwd/hands/src/lib.rs")+[Environment]::NewLine+[IO.File]::ReadAllText("$PSScriptRoot/render.rs"))
Copy-Item hands/src/greeting.rs target/greeting.rs
rustc --edition 2024 -O target/demo.rs -o target/greeting.exe
if ($LASTEXITCODE) { throw 'Compile failed' }
./target/greeting.exe
if ($LASTEXITCODE) { throw 'Render failed' }
ffmpeg -loglevel error -y -f rawvideo -pixel_format rgb24 -video_size 800x500 -framerate 30 -i target/greeting.rgb -c:v libx264 -crf 15 -pix_fmt yuv420p -movflags +faststart -an design/greeting/hands.mp4
if ($LASTEXITCODE) { throw 'Video failed' }
ffmpeg -loglevel error -y -i design/greeting/hands.mp4 -vf "fps=20,scale=560:-2:flags=lanczos,split[a][b];[a]palettegen[p];[b][p]paletteuse=dither=bayer:bayer_scale=3:diff_mode=rectangle" -loop 0 design/greeting/hands.gif
if ($LASTEXITCODE) { throw 'GIF failed' }
} finally { Pop-Location }
