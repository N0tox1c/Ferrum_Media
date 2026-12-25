#!/usr/bin/env python3
"""Authored Xbox IMA WAVE data and forced pinned FFmpeg9.1 decoder."""
import argparse,random,json,subprocess,struct
from pathlib import Path
from check_wave06 import run,sha,need,hexdump

def block(ch,pat,j,r):
 if pat=='anchor':indexes=[0]*ch;samples=[1234,-2345][:ch]
 elif pat=='sweep':indexes=[0,88][:ch] if j%2==0 else [88,0][:ch];samples=[0]*ch
 elif pat=='clipping':indexes=[88]*ch;samples=[32760,-32760][:ch]
 elif pat=='index':indexes=[j%89,(88-j)%89][:ch];samples=[(-1 if c else 1)*(j*171%32768) for c in range(ch)]
 else:indexes=[r.randrange(89) for _ in range(ch)];samples=[r.randint(-32768,32767) for _ in range(ch)]
 b=b''.join(struct.pack('<hBB',p,i,0) for i,p in zip(indexes,samples))
 for g in range(8):
  for c in range(ch):
   if pat=='anchor':v=bytes(4)
   elif pat=='sweep':v=bytes((j*32+4*g+i+c*97)%256 for i in range(4))
   elif pat=='clipping':v=bytes([0x77 if c==0 else 0xff])*4
   elif pat=='isolation':v=bytes(4) if c==1 else r.randbytes(4)
   else:v=r.randbytes(4)
   b+=v
 return b
def wave(rate,ch,raw):
 align=36*ch
 fmt=struct.pack('<HHIIHHHHI',0xfffe,ch,rate,rate*align//64,align,4,22,4,4 if ch==1 else 3)+struct.pack('<I',0x69)+bytes.fromhex('00001000800000aa00389b71')
 body=b'WAVEfmt '+struct.pack('<I',len(fmt))+fmt+b'data'+struct.pack('<I',len(raw))+raw
 return b'RIFF'+struct.pack('<I',len(body))+body

def main():
 p=argparse.ArgumentParser(description=__doc__)
 for name in ('candidate','ffmpeg','ffprobe'):p.add_argument('--'+name,required=True,type=Path);p.add_argument('--'+name+'-sha',required=True)
 a=p.parse_args();fm,ff,fp=(getattr(a,n).resolve() for n in ('candidate','ffmpeg','ffprobe'))
 for b,name in ((fm,'candidate'),(ff,'ffmpeg'),(fp,'ffprobe')):
  need(sha(b.read_bytes())==getattr(a,name+'_sha'),'pin mismatch')
  if name!='candidate':need(run([b,'-version']).startswith((name+' version 9.1 ').encode()),'wrong reference')
 cases=[];rejected=[]
 for rate in [22050,24000,32000,44100,48000]:
  for ch in [1,2]:
   for pat,n in [('anchor',1),('sweep',16),('noise',19),('clipping',7),('index',89),('isolation',8),('bound',4096//(36*ch)),('padding',2)]:
    r=random.Random(13790+rate+ch+n);blocks=[block(ch,pat,j,r) for j in range(n)]
    if pat=='padding':
     b=bytearray(blocks[0]);
     for c in range(ch):b[4*ch+7*4*ch+c*4+3]^=0xf0
     blocks[1]=bytes(b)
    # Native packet extent <=4096, so explicitly group big reference streams.
    raw=b''.join(blocks);f=wave(rate,ch,raw)
    j=json.loads(run([fp,'-v','error','-show_packets','-show_streams','-show_data','-of','json','pipe:0'],f))
    s=j['streams'][0]
    need(int(s['sample_rate'])==rate and s['channels']==ch and s['channel_layout']==('mono' if ch==1 else 'stereo'),'reference WAVE channel identity')
    need(b''.join(hexdump(pkt['data']) for pkt in j['packets'])==raw,'reference demux packet identity')
    ref=run([ff,'-v','error','-c:a','adpcm_ima_xbox','-i','pipe:0','-c:a','pcm_s16le','-f','s16le','pipe:1'],f)
    need(len(ref)==n*64*ch*2,'reference PCM extent')
    if pat=='padding':need(ref[:128*ch]==ref[128*ch:],'padding unexpectedly interpreted')
    for division in (min(n,4096//(36*ch)),1,min(n,7)):
     pieces=[b''.join(blocks[i:i+division]) for i in range(0,n,division)]
     wire=b''.join(struct.pack('<H',len(x))+x for x in pieces)
     dec=run([fm,'xbox-ima-decode77',rate,ch,-17],wire)
     need(dec==ref,f'native Xbox IMA mismatch {rate=} {pat=} {ch=} {division=}')
    cases.append(dict(rate=rate,channels=ch,pattern=pat,blocks=n,reference_packets=len(j['packets']),native_partitions=3,scalar_samples=len(ref)//2,wire_sha=sha(raw),pcm_sha=sha(ref)))
 def pack(b):return struct.pack('<H',len(b))+b
 valid=bytes(36)
 bad=[('empty',24000,1,0,b''),('truncated-prefix',24000,1,0,b'\0'),('truncated-packet',24000,1,0,b'\x08\0abc'),('empty-packet',24000,1,0,pack(b'')),('partial-block',24000,1,0,pack(bytes(35))),('partial-stereo',24000,2,0,pack(bytes(36))),('oversize-packet',24000,1,0,pack(bytes(4104))),('index-high',24000,1,0,pack(bytes(2)+b'\x59\0'+bytes(32))),('reserved',24000,1,0,pack(bytes(3)+b'\x01'+bytes(32))),('invalid-second-lane',24000,2,0,pack(bytes(6)+b'\x59\0'+bytes(64))),('unsupported-channel',24000,3,0,pack(bytes(108))),('unsupported-clock',8000,1,0,pack(valid)),('clock-overflow',24000,1,2**63-2,pack(valid)),('oversized-fixture',24000,1,0,bytes(65537)),('bad-trailing-packet',24000,1,0,pack(valid)+b'\0')]
 for label,rate,ch,pts,wire in bad:
  q=subprocess.run([fm,'xbox-ima-decode77',str(rate),str(ch),str(pts)],input=wire,capture_output=True,timeout=60)
  need(q.returncode!=0 and not q.stdout,'invalid acceptance '+label);rejected.append(label)
 print(json.dumps(dict(profile='Xbox IMA 36-byte/lane independent blocks, 64 samples, final upper nibble ignored, mono/stereo 22.05/24/32/44.1/48kHz; no WAV demux/encoder',candidate=a.candidate_sha,ffmpeg=a.ffmpeg_sha,ffprobe=a.ffprobe_sha,cases=cases,rejected=rejected),indent=2))
if __name__=='__main__':main()
