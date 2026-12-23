from pathlib import Path
import struct,hashlib,subprocess
R=Path.cwd()/'ferrum-qualification-downloads/reference-rebuilt/ffmpeg'
CO=[(256,0),(512,-256),(0,0),(192,64),(240,0),(460,-208),(392,-232)]
def ck(id,b):return id+struct.pack('<I',len(b))+b+(b'\0' if len(b)%2 else b'')
def wav(ch,fr,b):
    ex=struct.pack('<HH',fr,7)+b''.join(struct.pack('<hh',*c) for c in CO)
    fmt=struct.pack('<HHIIHHH',2,ch,8000,8000*len(b)//fr,len(b),4,len(ex))+ex
    return ck(b'RIFF',b'WAVE'+ck(b'fmt ',fmt)+ck(b'fact',struct.pack('<I',fr))+ck(b'data',b))
def run(a,s):return subprocess.run(list(map(str,a)),input=s,capture_output=True,check=True,timeout=10).stdout
def read(b,ch):
    n=2+2*(len(b)-7*ch)//ch
    return run([R,'-nostdin','-v','error','-i','pipe:0','-c:a','pcm_s16le','-f','s16le','pipe:1'],wav(ch,n,b))
if __name__=='__main__':
    for delta in [0,1,16,32767,32768,65535]:
        b=struct.pack('<BHhh',3,delta,-1,0)+b'\x11'
        print(delta,struct.unpack('<4h',read(b,1)))
