from pathlib import Path
import math,struct,random,subprocess,sys,json,hashlib
w=Path(__file__).parent; label=sys.argv[1]
ff=Path(sys.argv[2]);fp=Path(sys.argv[3]); driver=w/'target/debug/fm-codec-fixture'
H=lambda b:hashlib.sha256(b).hexdigest()
def run(cmd,b=b''):return subprocess.run(list(map(str,cmd)),input=b,stderr=subprocess.PIPE,stdout=subprocess.PIPE,check=True,timeout=30).stdout
cases=[]
for c in [1,2]:
    for j in [0,1,2,3]:
        n=2059+17*j;rate=48000 if c==2 else 44100
        rng=random.Random(137+c+j)
        if j==0:samples=[[-22,32764][k] for i in range(n) for k in range(c)]
        elif j==1:samples=[((i*3+k*2)%1000)-500 for i in range(n) for k in range(c)]
        elif j==2:samples=[int(9900*math.sin(0.13*i+0.001*k)+14111*math.cos(0.031*i+0.008*k)) for i in range(n) for k in range(c)]
        else:samples=[rng.randrange(-32768,32768) for i in range(n*c)]
        name=f'{label}-{c}-{j}';f=w/(name+'.flac');src=struct.pack('<%dh'%len(samples),*samples)
        args=[ff,'-v','error','-y','-nostdin','-f','s16le','-ar',rate,'-ac',c,'-i','pipe:0','-c:a','flac','-frame_size',1024]
        if j==1:args+=['-lpc_type','fixed']
        if j==2:args+=['-lpc_type','cholesky','-compression_level',10]
        run(args+[f],src)
        packets=json.loads(run([fp,'-v','error','-show_packets','-show_entries','packet=pts,duration,pos,size','-of','json',f]))['packets']
        blob=f.read_bytes();actual=b''
        for p in packets:
            pos,size=int(p['pos']),int(p['size'])
            actual+=run([driver,'flac-decode',rate,c,p['duration'],p['pts']],blob[pos:pos+size])
        assert actual==src,(name,len(src),len(actual))
        cases.append({'channels':c,'rate':rate,'profile':j,'frames':n,'packets':len(packets),'pcm_bytes':len(src),'pcm_sha':H(src),'flac_sha':H(blob)})
report={'result':'PASS','reference':run([ff,'-version']).decode().splitlines()[0],'reference_sha':H(ff.read_bytes()),'fixture_sha':H(driver.read_bytes()),'cases':cases}
(w/(label+'-cross.json')).write_text(json.dumps(report,indent=2)); print(label,len(cases),'streams',sum(x['packets'] for x in cases),'frames',sum(x['pcm_bytes'] for x in cases),'PCM bytes')
