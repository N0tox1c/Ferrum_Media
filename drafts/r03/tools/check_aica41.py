#!/usr/bin/env python3
"""Authored bounded AICA packet planes via explicit FFmpeg9.1 decoder override, not a container."""
import argparse,random,struct,tempfile,json,subprocess,re
from pathlib import Path
from check_wave06 import run,sha,need,hexdump
def main():
 p=argparse.ArgumentParser(description=__doc__)
 for name in ('candidate','ffmpeg','ffprobe'):p.add_argument('--'+name,required=True,type=Path);p.add_argument('--'+name+'-sha',required=True)
 a=p.parse_args();fm,ff,fp=(getattr(a,n).resolve() for n in ('candidate','ffmpeg','ffprobe'))
 for b,name in ((fm,'candidate'),(ff,'ffmpeg'),(fp,'ffprobe')):
  need(sha(b.read_bytes())==getattr(a,name+'_sha'),'pin mismatch')
  if name!='candidate':need(run([b,'-version']).startswith((name+' version 9.1 ').encode()),'wrong reference')
 cases=[];rejected=[]
 with tempfile.TemporaryDirectory() as td:
  f=Path(td)/'authored.u8'
  for rate,plane in ((8000,256),(16000,512),(22050,1024),(32000,1024),(44100,2048),(48000,2048)):
   for ch in (1,2):
    layout='mono' if ch==1 else 'stereo'
    for pat,n in (('one-byte',1),('all-nibbles',256),('noise',plane*2+257),('edges',plane*2+19)):
     r=random.Random(13790+rate+ch);wire=bytearray();sizes=[]
     for off in range(0,n,plane):
      count=min(plane,n-off);sizes.append(count*ch)
      for lane in range(ch):
       for i in range(count):
        v=0x01 if lane==0 else 0xfe
        if pat=='all-nibbles':v=(i+lane*137)%256
        elif pat=='noise':v=r.randrange(256)
        elif pat=='edges':v=(0x77,0x88,0x00,0xff,0x07,0xf8)[(i+lane)%6]
        wire.append(v)
     f.write_bytes(wire)
     opts=['-f','u8','-sample_rate',rate,'-ch_layout',layout]
     j=json.loads(run([fp,'-v','error',*opts,'-show_packets','-show_streams','-show_data','-of','json',f]))
     info=j['streams'][0];need(info['codec_name']=='pcm_u8' and int(info['sample_rate'])==rate and info['channels']==ch,'raw oracle carrier mismatch')
     need(b''.join(hexdump(pkt['data']) for pkt in j['packets'])==wire,'raw oracle byte mismatch')
     # PCM U8 is only a raw byte carrier: forced AICA audio decoder is mandatory.
     q=subprocess.run([ff,'-v','debug','-debug_ts',*map(str,opts),'-c:a','adpcm_aica','-i',f,'-c:a','pcm_s16le','-f','s16le','pipe:1'],capture_output=True,timeout=60)
     need(q.returncode==0 and b'adpcm_aica' in q.stderr,'actual AICA decoder not confirmed')
     # Forced codec changes demux packet size: debug_ts durations observe actual packets.
     ticks=[int(t) for t in re.findall(rb'demuxer ->[^\n]*? duration:(\d+)',q.stderr)]
     need(ticks==[sz//ch*2 for sz in sizes],f'actual reference decode packet layout {ticks=} {sizes=}')
     ref=q.stdout;need(len(ref)==len(wire)*4,'reference PCM extent')
     dec=run([fm,'aica-decode41',rate,ch,-3,plane],wire)
     need(dec==ref,f'native decode mismatch {rate=} {pat=} {ch=}')
     cases.append(dict(rate=rate,channels=ch,pattern=pat,packet_plane_bytes=plane,reference_packets=len(sizes),frames=n*2,scalar_samples=len(wire)*2,wire_sha=sha(wire),pcm_sha=sha(dec)))
   # Reframe a maximum-sized native plane as smaller equivalent oracle packets.
   # The two lane histories must remain continuous despite planar wire repacking.
   for ch in (1,2):
    layout='mono' if ch==1 else 'stereo';rng=random.Random(rate+ch+331)
    lanes=[bytes(rng.randrange(256) for _ in range(4096)) for _ in range(ch)]
    whole=b''.join(lanes);oracle=b''.join(l[off:off+plane] for off in range(0,4096,plane) for l in lanes);f.write_bytes(oracle)
    opts=['-f','u8','-sample_rate',rate,'-ch_layout',layout]
    q=subprocess.run([ff,'-v','debug','-debug_ts',*map(str,opts),'-c:a','adpcm_aica','-i',f,'-c:a','pcm_s16le','-f','s16le','pipe:1'],capture_output=True,timeout=60)
    ticks=[int(t) for t in re.findall(rb'demuxer ->[^\n]*? duration:(\d+)',q.stderr)]
    need(q.returncode==0 and b'adpcm_aica' in q.stderr and ticks==[2*plane]*(4096//plane),'reframed actual reference packets')
    dec=run([fm,'aica-decode41',rate,ch,-3,4096],whole)
    need(dec==q.stdout and len(dec)==len(whole)*4,'maximum plane reframe mismatch')
    cases.append(dict(rate=rate,channels=ch,pattern='max-plane-reframe',packet_plane_bytes=4096,reference_packets=len(ticks),frames=8192,scalar_samples=len(whole)*2,wire_sha=sha(whole),oracle_wire_sha=sha(oracle),pcm_sha=sha(dec)))
   bad=[('partial-stereo',rate,2,0,plane,bytes(3)),('wrong-channels',rate,3,0,plane,bytes(6)),('unsupported-rate',rate+1,1,0,plane,bytes(1)),('clock-overflow',rate,1,2**63-1,plane,bytes(1)),('plane-zero',rate,1,0,0,bytes(1)),('plane-oversized',rate,1,0,4097,bytes(1)),('fixture-oversized',rate,1,0,plane,bytes(65537)),('empty',rate,1,0,plane,b'')]
   for label,*v,data in bad:
    q=subprocess.run([fm,'aica-decode41',*map(str,v)],input=data,capture_output=True,timeout=60)
    need(q.returncode!=0 and not q.stdout,'expected rejection '+label);rejected.append([rate,label])
 print(json.dumps(dict(profile='AICA mono/stereo raw planar packet bytes low nibble first; FFmpeg explicit decoder, no container',candidate=a.candidate_sha,ffmpeg=a.ffmpeg_sha,ffprobe=a.ffprobe_sha,cases=cases,rejected=rejected),indent=2))
if __name__=='__main__':main()
