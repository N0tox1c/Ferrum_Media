import os,subprocess,struct,hashlib,json
from pathlib import Path
w=Path(__file__).parent;ff=Path.cwd()/'ferrum-qualification-downloads/reference-rebuilt/ffmpeg';rust=w/'target/debug/fm-codec-fixture'
def ck(n,v): return n+struct.pack('<I',len(v))+v
blocks=[struct.pack('<hBB4B',0,i,0,n|n<<4,0x4f,0x91,0x07) for i in range(89) for n in range(16)]
wav=ck(b'RIFF',b'WAVE'+ck(b'fmt ',struct.pack('<HHIIHHHH',0x11,1,8000,7111,8,4,2,9))+ck(b'fact',struct.pack('<I',9*len(blocks)))+ck(b'data',b''.join(blocks)))
def run(args,b):return subprocess.check_output(args,input=b,stderr=subprocess.PIPE,timeout=10)
ref=run([ff,'-v','error','-i','pipe:0','-c:a','pcm_s16le','-f','s16le','pipe:1'],wav)
act=b''.join(run([rust,'decode','adpcm_ima_wav','8000','1'],block) for block in blocks)
assert ref==act and len(ref)==len(blocks)*18
out=dict(result='PASS',scope='IMA WAV mono 4bit: all starting index * first nibble, then 7 transitions',starting_indices=89,first_nibbles=16,blocks=len(blocks),pcm_values=len(act)//2,pcm_sha256=hashlib.sha256(act).hexdigest(),wave_sha256=hashlib.sha256(wav).hexdigest(),ffmpeg_sha256=hashlib.sha256(ff.read_bytes()).hexdigest(),rust_sha256=hashlib.sha256(rust.read_bytes()).hexdigest())
(w/'all-states.json').write_text(json.dumps(out,indent=2)); print(json.dumps(out))
