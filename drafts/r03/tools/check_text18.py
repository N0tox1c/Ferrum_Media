#!/usr/bin/env python3
"""Independent raw UTF-8 subtitle packet crossreads; no native NUT mux claim."""
import argparse,hashlib,json,subprocess,tempfile
from pathlib import Path
p=argparse.ArgumentParser()
for n in ('candidate','ffmpeg','ffprobe'):
    p.add_argument('--'+n,required=True,type=Path)
    p.add_argument('--'+n+'-sha',required=True)
a=p.parse_args()
def sha(b):return hashlib.sha256(b).hexdigest()
pins={n:sha(getattr(a,n).read_bytes()) for n in ('candidate','ffmpeg','ffprobe')}
for n,v in pins.items():
    if v!=getattr(a,n+'_sha'):raise ValueError(n+' binary hash mismatch')
assert pins['ffmpeg']=='fa56dcc7542a9926271548d41c536f5579ddbd108549691042ae981e5ff02651'
assert pins['ffprobe']=='4449b09ba82a531f50534f712261f196a4afa20f6ccd3d73e34b642d93268154'
def run(argv,b=None,ok=True):
    r=subprocess.run(list(map(str,argv)),input=b,capture_output=True,timeout=30)
    if ok and r.returncode:raise ValueError(r.stderr.decode(errors='replace'))
    if not ok and (r.returncode<=0 or r.stdout or b'panicked' in r.stderr):raise ValueError('bad input not cleanly rejected')
    return r.stdout
for n in ('ffmpeg','ffprobe'):
    assert run([getattr(a,n),'-version']).startswith((n+' version 9.1 ').encode())
def packet(path):
    d=json.loads(run([a.ffprobe,'-v','error','-show_packets','-show_streams','-of','json',path]))
    st,=d['streams']; q,=d['packets']
    assert st['codec_name']=='text' and st['codec_tag_string']=='UTF8'
    start,n=int(q['pos']),int(q['size']); data=path.read_bytes()
    assert start>=0 and start+n<=len(data)
    return data,start,n
cases=[];rejected=[]
with tempfile.TemporaryDirectory() as td:
    nut=Path(td)/'reference.nut'; native=Path(td)/'native.nut'; cross=Path(td)/'cross.nut'
    for text in ['Hello, world!','Résumé — Привет 🌱\n第二行','First line\nSecond line','日本語・한국어・العربية','0 12345 ? ! , . ; : -']:
        raw=text.encode(); srt=b'1\n00:00:00,000 --> 00:00:02,000\n'+raw+b'\n\n'
        run([a.ffmpeg,'-y','-v','error','-f','srt','-i','pipe:0','-c:s','text','-f','nut',nut],srt)
        data,at,n=packet(nut); ref=data[at:at+n]
        out=run([a.candidate,'subtitle-decode','text',-125,2000],ref)
        enc=run([a.candidate,'subtitle-encode','text',-125,2000],raw)
        if ref!=raw or out!=raw or enc!=ref:raise ValueError('text packet mismatch')
        native.write_bytes(data[:at]+enc+data[at+n:])
        run([a.ffmpeg,'-y','-v','error','-f','nut','-i',native,'-c:s','text','-f','nut',cross])
        d,pos,l=packet(cross); assert d[pos:pos+l]==raw
        cases.append(dict(bytes=len(raw),sha256=sha(raw)))
    for op in ('encode','decode'):
        for data in (b'bad\xff',b'<i>style</i>',b'a\n\nb',b'a\x00b'):
            run([a.candidate,'subtitle-'+op,'text',0,1000],data,False)
            rejected.append(dict(operation=op,input_sha256=sha(data)))
print(json.dumps(dict(profile='raw UTF8 plain subtitle packet',binaries=pins,passed=len(cases),cases=cases,rejected=rejected),indent=2))
