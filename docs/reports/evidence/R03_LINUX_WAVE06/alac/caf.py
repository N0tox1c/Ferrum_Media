import struct
def caf(cookie,packets,n):
 cfg=cookie[-24:];size=struct.unpack_from('>I',cfg)[0];ch=cfg[9];rate=struct.unpack_from('>I',cfg,20)[0]
 def chunk(k,data):return struct.pack('>4sQ',k,len(data))+data
 def var(n):
  a=[n&127];n>>=7
  while n:a.append(128+(n&127));n>>=7
  return bytes(reversed(a))
 desc=struct.pack('>d4sIIIII',rate,b'alac',0,0,size,ch,0)
 kuki=bytes.fromhex('0000000c66726d61616c616300000024616c616300000000')+cfg
 pakt=struct.pack('>qqii',len(packets),n,0,0)+b''.join(var(len(x)) for x in packets)
 return b'caff\0\1\0\0'+chunk(b'desc',desc)+chunk(b'kuki',kuki)+chunk(b'data',b'\0'*4+b''.join(packets))+chunk(b'pakt',pakt)
if __name__=='__main__':
 import subprocess
 ff='/workspace/scratch/1d9c1485472d/ferrum-qualification-downloads/reference-rebuilt/ffmpeg'
 for base in ('sine1','sine2','noise2'):
  out=caf(open(base+'.cfg','rb').read(),[open(base+'.'+str(i),'rb').read() for i in [0,1]],8000)
  open('test.caf','wb').write(out)
  x=subprocess.check_output([ff,'-v','error','-i','test.caf','-f','s16le','-'])
  assert x==open(base+'.raw','rb').read()
 print('CAF wrapper validated')
