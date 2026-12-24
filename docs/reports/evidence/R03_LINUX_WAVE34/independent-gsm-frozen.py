import ctypes, hashlib, subprocess as S,random, struct, pathlib,json,math
root=pathlib.Path.cwd()
probe=root/'reviewer33-target/debug/fm-codec-fixture'; ff=root/'ferrum-qualification-downloads/reference-rebuilt/ffmpeg'; lib=pathlib.Path('/usr/lib/x86_64-linux-gnu/libgsm.so.1.0.19')
h=lambda b:hashlib.sha256(b).hexdigest()
assert h(ff.read_bytes())=='fa56dcc7542a9926271548d41c536f5579ddbd108549691042ae981e5ff02651'
assert h(lib.read_bytes())=='48b02117a3edb6834a2063e1f17fb1e50ac8354e1a9c309b20303ef47294c2aa'
g=ctypes.CDLL(str(lib));g.gsm_create.restype=ctypes.c_void_p
g.gsm_destroy.argtypes=[ctypes.c_void_p];g.gsm_decode.argtypes=[ctypes.c_void_p,ctypes.POINTER(ctypes.c_ubyte),ctypes.POINTER(ctypes.c_short)];g.gsm_decode.restype=ctypes.c_int
g.gsm_encode.argtypes=[ctypes.c_void_p,ctypes.POINTER(ctypes.c_short),ctypes.POINTER(ctypes.c_ubyte)];g.gsm_encode.restype=None
def wire(samples):
 e=g.gsm_create(); out=bytearray()
 try:
  for i in range(0,len(samples),160):
   v=(ctypes.c_short*160)(*samples[i:i+160]);b=(ctypes.c_ubyte*33)();g.gsm_encode(e,v,b);out+=bytes(b)
 finally:g.gsm_destroy(e)
 return bytes(out)
def libdecode(w):
 e=g.gsm_create(); out=[]
 try:
  for i in range(0,len(w),33):
   p=(ctypes.c_short*160)();assert g.gsm_decode(e,(ctypes.c_ubyte*33).from_buffer_copy(w[i:i+33]),p)==0;out+=list(p)
 finally:g.gsm_destroy(e)
 return out
def run(a,s):return S.run(a,input=s,check=True,stdout=S.PIPE,stderr=S.PIPE).stdout
cases=[]
for name in ['silence','tone','impulse','low_noise','full_noise_1','full_noise_2','edge']:
 r=random.Random(9381 if name.endswith('1') else 9382);n=160*100
 samples=[0 if name=='silence' else round(12000*math.sin(2*math.pi*400*i/8000)) if name=='tone' else (32767 if i%71==0 else 0) if name=='impulse' else r.randrange(-256,256) if name=='low_noise' else (-32768 if i%2 else 32767) if name=='edge' else r.randrange(-32768,32768) for i in range(n)]
 w=wire(samples); a=list(struct.unpack('<%dh'%n,run([probe,'gsm-libgsm-decode','8000','1','-160'],w))); b=libdecode(w); c=list(struct.unpack('<%dh'%n,run([ff,'-v','error','-f','gsm','-i','pipe:','-c:a','pcm_s16le','-f','s16le','pipe:1'],w)))
 assert a==b,name
 dif=[x-y for x,y in zip(a,c)]
 row={'name':name,'frames':n//160,'samples':n,'native_libgsm_exact':a==b,'diff_count':sum(d!=0 for d in dif),'peak':max(map(abs,dif)),'rms':math.sqrt(sum(d*d for d in dif)/n),'first_diff':next(((i,a[i],c[i]) for i,d in enumerate(dif) if d),None),'wire_sha':h(w)}
 print(row,flush=True);cases.append(row)
(root/'reviewer34/log/gsm-variance-frozen.json').write_text(json.dumps({'ffmpeg_sha':h(ff.read_bytes()),'libgsm_sha':h(lib.read_bytes()),'probe_sha':h(probe.read_bytes()),'cases':cases},indent=2))
