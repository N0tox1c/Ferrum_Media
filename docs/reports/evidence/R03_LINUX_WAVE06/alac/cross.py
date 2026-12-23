"""Independent native ALAC candidate vs pinned FFmpeg 9.1 packet oracle."""
import struct,math,random,subprocess,hashlib,tempfile,json,argparse,pathlib,re
from caf import caf
def sha(x):return hashlib.sha256(x).hexdigest()
def run(cmd,inp=None):return subprocess.run([str(x) for x in cmd],input=inp,capture_output=True,check=True,timeout=30).stdout
def hexd(t):return bytes.fromhex(''.join(re.split(r'\s{2,}',l.split(':',1)[1].strip(),maxsplit=1)[0].replace(' ','') for l in t.splitlines() if ':' in l))
def main():
 a=argparse.ArgumentParser();a.add_argument('fixture',type=pathlib.Path);a.add_argument('oracle_dir',type=pathlib.Path);args=a.parse_args()
 fm=args.fixture.resolve();ff=args.oracle_dir/'ffmpeg';fp=args.oracle_dir/'ffprobe'
 assert sha(ff.read_bytes())=='fa56dcc7542a9926271548d41c536f5579ddbd108549691042ae981e5ff02651'
 assert sha(fp.read_bytes())=='4449b09ba82a531f50534f712261f196a4afa20f6ccd3d73e34b642d93268154'
 cases=[]
 with tempfile.TemporaryDirectory() as td:
  dest=pathlib.Path(td)
  for ch in [1,2]:
   for name in ['zero','sine','noise','ramp','impulse','extreme']:
    rate=44100;n={'zero':8000,'sine':8300,'noise':4096,'ramp':4095,'impulse':8193,'extreme':4097}[name];rng=random.Random(23)
    def sample(i,c):
     if name=='zero':return 0
     if name=='sine':return int(15000*math.sin(i*.024+c*.1))
     if name=='noise':return rng.randrange(-32768,32768)
     if name=='ramp':return (i*3+c*10)%65536-32768
     if name=='impulse':return (32767 if c==0 else -32768) if i%161==0 else 0
     return 32767 if (i+c)%4==0 else -32768 if (i+c)%4==1 else 0
    src=struct.pack('<%dh'%(n*ch),*(sample(i,c) for i in range(n) for c in range(ch)))
    m4=dest/'ref.m4a';ca=dest/'native.caf'
    run([ff,'-v','error','-y','-f','s16le','-ar',rate,'-ac',ch,'-i','pipe:0','-c:a','alac',m4],src)
    j=json.loads(run([fp,'-v','error','-show_packets','-show_streams','-show_data','-of','json',m4]))
    cfg=hexd(j['streams'][0]['extradata']);prefix=struct.pack('>I',len(cfg))+cfg
    packets=[];actual=b'';rawcount=0;refraw=0;offset=0
    for p in j['packets']:
     dur=int(p['duration']);start=int(p['pts']);assert start==offset
     data=hexd(p['data'])
     actual+=run([fm,'alac-decode',rate,ch,dur,start],prefix+data)
     native=run([fm,'alac-encode',rate,ch,start],prefix+src[start*ch*2:(start+dur)*ch*2])
     packets.append(native);rawcount+=(native[2]>>1)&1;refraw+=(data[2]>>1)&1;offset+=dur
    assert actual==src and offset==n
    ca.write_bytes(caf(cfg,packets,n));decoded=run([ff,'-v','error','-i',ca,'-f','s16le','-'])
    assert decoded==src,(name,ch)
    cases.append(dict(signal=name,channels=ch,pcm_bytes=len(src),samples=n,native_packets=len(packets),native_escape=rawcount,reference_escape=refraw,pcm_sha256=sha(src)))
 assert any(c['native_escape'] for c in cases) and any(c['native_packets']>c['native_escape'] for c in cases)
 print(json.dumps(dict(result='PASS',oracle_sha256=sha(ff.read_bytes()),fixture_sha256=sha(fm.read_bytes()),per_direction_bytes=sum(c['pcm_bytes'] for c in cases),cases=cases),indent=2))
if __name__=='__main__':main()
