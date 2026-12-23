from pathlib import Path
import struct
d=Path('/tmp/fm-vorbis'); raw=(d/'test.ogg').read_bytes()
pos=0; packets=[]; partial=b''
while pos<len(raw):
 assert raw[pos:pos+4]==b'OggS'
 n=raw[pos+26]; seg=raw[pos+27:pos+27+n];pos+=27+n
 for z in seg:
  partial+=raw[pos:pos+z];pos+=z
  if z<255: packets.append(partial);partial=b''
assert not partial
a,b,c,*data=packets
def lace(n):return bytes([255])*(n//255)+bytes([n%255])
cfg=b'\2'+lace(len(a))+lace(len(b))+a+b+c
rows=[(int(l.split(',')[0]),int(l.split(',')[1])) for l in (d/'frame.csv').read_text().splitlines()]
print(len(rows),len(data),rows[-1]); seq=struct.pack('>I',len(cfg))+cfg; 
for (p,n),packet in zip([(0,0)]+rows[:-1],data):
 seq+=struct.pack('>qII',p,n,len(packet))+packet
(d/'test.seq').write_bytes(seq)
