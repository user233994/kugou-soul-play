from pathlib import Path
import json, hashlib, shutil, zipfile, os, difflib
from datetime import datetime
import argparse
from prepare_github_source import source_files, public_bytes
parser=argparse.ArgumentParser()
parser.add_argument("--variant", default="")
variant=parser.parse_args().variant
assert not variant or variant.replace("-", "").isalnum()
stem="Soul-Kugou"+("-"+variant if variant else "")
root=Path(__file__).resolve().parents[1]
release=root/'release';bundle=release/(stem+'-Portable');engine=bundle/'soul-engine'
assert bundle.resolve().is_relative_to(root) and (bundle/'KugouAvaloniaPlayer.exe').is_file()
engine.mkdir(exist_ok=True)
for name in ['soul-playback-host.exe','soxr.dll']:
 source=root/'Soul-engine/target/release'/name
 assert source.is_file(),source
 shutil.copy2(source,engine/name)
# Official app-local VC runtime payload: native Rust/C++ host needs these even
# though the .NET app itself is self-contained. Never copy DLLs from System32.
redist_base=Path(os.environ.get('VCToolsRedistDir',r'C:\Program Files (x86)\Microsoft Visual Studio\2022\BuildTools\VC\Redist\MSVC'))
crt_dirs=[redist_base/'x64/Microsoft.VC143.CRT'] if (redist_base/'x64/Microsoft.VC143.CRT').is_dir() else sorted(redist_base.glob('*/x64/Microsoft.VC143.CRT'),reverse=True)
assert crt_dirs, 'VC x64 redistributable directory not found; set VCToolsRedistDir'
crt=crt_dirs[0]
for name in ['vcruntime140.dll','vcruntime140_1.dll','msvcp140.dll']:
 assert (crt/name).is_file(),crt/name
for dll in crt.glob('*.dll'):
 shutil.copy2(dll,bundle/dll.name);shutil.copy2(dll,engine/dll.name)
(bundle/'portable.mode').write_text('Use ./data for settings and cache when launching EXE directly.\n',encoding='utf-8')
if variant=='FmStrategies-Defaults':
 shutil.copy2(root/'config/portable-defaults.json',bundle/'portable-defaults.json')
if (root/'config/theme-template.json').is_file():
 themes_dir=bundle/'themes';themes_dir.mkdir(exist_ok=True)
 shutil.copy2(root/'config/theme-template.json',themes_dir/'theme-template.json')
licenses=bundle/'licenses';licenses.mkdir(exist_ok=True)
shutil.copy2(root/'Soul-engine/LICENSE',licenses/'Soul-AGPL-3.0.txt')
shutil.copy2(root/'KugouMusic.NET/LICENSE',licenses/'Kugou-MIT.txt')
shutil.copy2(root/'Soul-engine/r8brain-free-src-master/LICENSE',licenses/'r8brain-LICENSE.txt')
shutil.copytree(root/'Soul-engine/libraries/soul-soxr/distribution',licenses/'soxr',dirs_exist_ok=True)
shutil.copy2(root/'Soul-engine/libraries/soul-soxr/vendor/soxr-0.1.3/COPYING.LGPL',licenses/'soxr/COPYING.LGPL')
usage=root/('verification/FM-STRATEGIES-USAGE.md' if variant=='FmStrategies-Defaults' else 'verification/LARGE-BUFFER-USAGE.md' if variant in {'LargeBuffer','LargeBuffer-SettingsBack'} else 'verification/SEEK-RESPONSIVE-USAGE.md' if variant=='SeekResponsive' else 'verification/EXCLUSIVE-RECOVERY-USAGE.md' if variant=='ExclusiveRecovery' else 'README-ZH.md')
shutil.copy2(usage,bundle/'使用说明.md')
audit=root/('verification/FM-STRATEGIES-AUDIT.md' if variant=='FmStrategies-Defaults' else 'verification/LARGE-BUFFER-AUDIT.md' if variant in {'LargeBuffer','LargeBuffer-SettingsBack'} else 'verification/SEEK-RESPONSIVE-AUDIT.md' if variant=='SeekResponsive' else 'verification/EXCLUSIVE-RECOVERY-AUDIT.md' if variant=='ExclusiveRecovery' else 'verification/STREAM-RECOVERY-AUDIT.md' if variant=='StreamRecovery' else 'verification/DEVICE-SWITCH-AUDIT.md' if variant=='DeviceSwitch' else 'verification/AUTO-FORMAT-AUDIT.md' if variant=='AutoFormat' else 'verification/FINAL-AUDIT.md')
if audit.exists():shutil.copy2(audit,bundle/'验证摘要.md')
(licenses/'THIRD-PARTY.txt').write_text('This distribution includes third-party components retaining their own licenses.\nBASS/ManagedBass, Microsoft Visual C++ redistributables and bundled Avalonia/.NET/Skia dependencies are not relicensed by this package.\nFor commercial use, review BASS licensing and all dependency notices.\nCorresponding integration source is distributed alongside this archive.\nlibsoxr remains a replaceable DLL; its unmodified original source archive and LGPL terms are included.\n',encoding='utf-8')
(bundle/'启动-Soul酷狗.cmd').write_bytes('@echo off\r\npowershell.exe -NoProfile -ExecutionPolicy Bypass -File "%~dp0Start-SoulKugou.ps1"\r\n'.encode('utf-8'))
(bundle/'Start-SoulKugou.ps1').write_text('''$ErrorActionPreference='Stop'
$env:SOUL_KUGOU_PROFILE=Join-Path $PSScriptRoot 'data'
$directory=Join-Path $env:SOUL_KUGOU_PROFILE 'kugou'
New-Item -ItemType Directory -Force -Path $directory | Out-Null
$config=Join-Path $directory 'AvaloniaPlayerSettings.json'
$db=Join-Path $directory 'kugou-player.db'
if((-not (Test-Path -LiteralPath $config)) -and (-not (Test-Path -LiteralPath $db))){
    $defaults=Join-Path $PSScriptRoot 'portable-defaults.json'
    if(Test-Path -LiteralPath $defaults){
        Copy-Item -LiteralPath $defaults -Destination $config
    }else{
        '{"UseSoulPlayback":true,"AppTheme":"SilverMint","SoulExclusive":true,"SoulResampler":"soxr","AutoCheckUpdate":false}' | Set-Content -LiteralPath $config -Encoding UTF8
    }
}
Start-Process -FilePath (Join-Path $PSScriptRoot 'KugouAvaloniaPlayer.exe') -WorkingDirectory $PSScriptRoot -WindowStyle Hidden
''',encoding='utf-8-sig')
# Reusable source patches, never modify original directories.
text_ext={'.cs','.axaml','.csproj','.rs','.toml','.lock'}
skip={'bin','obj','target','node_modules','.git','release','.build-tools','data'}
def files(folder):
 for directory,dirs,names in os.walk(folder):
  dirs[:]=[d for d in dirs if d not in skip]
  for name in names:yield Path(directory)/name
for original_name,new_name in [('Soul-player','Soul-engine'),('KugouMusic.NET-master','KugouMusic.NET')]:
 original=root.parent/original_name;changed=[]
 if not original.is_dir():continue
 for p in files(root/new_name):
  if p.suffix not in text_ext:continue
  rel=p.relative_to(root/new_name);old=original/rel
  before=old.read_text(encoding='utf-8-sig') if old.is_file() else ''
  after=p.read_text(encoding='utf-8-sig')
  if before==after:continue
  changed.extend(difflib.unified_diff(before.splitlines(keepends=True),after.splitlines(keepends=True),fromfile='a/'+rel.as_posix() if old.is_file() else '/dev/null',tofile='b/'+rel.as_posix()))
 (root/'patches'/f'{new_name}.patch').write_text(''.join(changed),encoding='utf-8')
sourcezip=release/(stem+'-Source.zip')
# Reuse the explicit public-source policy: no profiles, before-state copies,
# credentials, local endpoint IDs or upstream release workflows in source ZIPs.
with zipfile.ZipFile(sourcezip,'w',zipfile.ZIP_DEFLATED,compresslevel=6) as z:
 for relative, source in source_files(root):
  data, _ = public_bytes(relative, source)
  z.writestr(relative, data)
manifest={'format':1,'variant':variant,'build':datetime.now().astimezone().isoformat(timespec='seconds'),'platform':'Windows x64','files':{}}
for p in files(bundle):
 if p.name=='build-manifest.json':continue
 manifest['files'][p.relative_to(bundle).as_posix()]=hashlib.sha256(p.read_bytes()).hexdigest()
manifest['sourceArchiveSHA256']=hashlib.sha256(sourcezip.read_bytes()).hexdigest()
(bundle/'build-manifest.json').write_text(json.dumps(manifest,ensure_ascii=False,indent=2),encoding='utf-8')
portable=release/(stem+'-Windows-x64-Portable.zip')
with zipfile.ZipFile(portable,'w',zipfile.ZIP_DEFLATED,compresslevel=6) as z:
 for p in files(bundle):z.write(p,stem+'-Portable/'+p.relative_to(bundle).as_posix())
print('PACKAGED',portable,portable.stat().st_size)
print('SOURCE',sourcezip,sourcezip.stat().st_size)
