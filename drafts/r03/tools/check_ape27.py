"""APE 3990 Fast bounded packet decode, using authored synthetic PCM fixtures."""
import argparse,base64,hashlib,json,subprocess,tempfile,struct
from pathlib import Path
p=argparse.ArgumentParser()
for n in ('candidate','ffmpeg','ffprobe','candidate-sha','ffmpeg-sha','ffprobe-sha'):p.add_argument('--'+n,required=True)
a=p.parse_args()
for v,h in [(a.candidate,a.candidate_sha),(a.ffmpeg,a.ffmpeg_sha),(a.ffprobe,a.ffprobe_sha)]:assert hashlib.sha256(Path(v).read_bytes()).hexdigest()==h
def run(args,data=None):return subprocess.check_output(args,input=data)
cases=[];rejected=[]
FIXTURES={(1, 0): 'TUFDIJYPAAA0AAAAGAAAAAQAAAAsAAAAEAAAAAAAAAAAAAAA7r187GZSFgseurTdI3cVsOgDAAAAIAEAQAAAAAEAAAAQAAEARKwAAHwAAABSSUZGpAAAAFdBVkVmbXQgEAAAAAEAAQBErAAAiFgBAAIAEABkYXRhgAAAAE59VOEBAAAAAAAAAAAAAAA=', (1, 1): 'TUFDIJYPAAA0AAAAGAAAAAQAAAAsAAAAgAAAAAAAAAAAAAAAovFlKUKNKe2PdwvbtUV6d+gDAAAAIAEAYQAAAAEAAAAQAAEARKwAAHwAAABSSUZG5gAAAFdBVkVmbXQgEAAAAAEAAQBErAAAiFgBAAIAEABkYXRhwgAAAC8jnl9XAwAA43xlARJ8hWq5g7DhUT0VSeqgIe4YZS+L35DkzK5CvzZBlabX9DbrdpQZYzBso+uaIT1vCZsQgm390x1WjYr/qYlKguuGMbfT3E7ah2O8W5iCPKwqm156WNGTnlVkzDAdz/XGRV0I9wz5BfLqk1yE7wDgq3wAAACM', (1, 2): 'TUFDIJYPAAA0AAAAGAAAAAQAAAAsAAAAKAEAAAAAAAAAAAAASHjNSQqcSBkzpcvz7f91fugDAAAAIAEAggAAAAEAAAAQAAEARKwAAHwAAABSSUZGKAEAAFdBVkVmbXQgEAAAAAEAAQBErAAAiFgBAAIAEABkYXRhBAEAAH/pazk3JgAAkN7gNd1wNWuKP4+ePTIAoKvfKXD4Bqb6oaRtJc0p5/390++5zf74bF7zajNNS0NziS5y5ReyAo3xU0LVjGTIt/99oInpEjrvVjGsZwYkpyUs300QcDq0PRlP3CeTgtXx35XMaP4+i12QikJ+zwBG3CgdDXEGGfOSOA+0irY8cMcwed4mNkvkdDAoZM8wsIjf59pdS9T2pJIubREHN7wYexokofhWGGSLg2CAT3VuwaYG65hu0Pj3qPsHKNlC5XYuPxY0ABjgk4A9HDv89j8hkayh6MwV/V+Fv9CQB2lyjpt8q/bQXs46O1ilt46zZ0O872lcFNdMAZYsEj6kxcVIiCUAMY9j+YrNTynfsVNbON4sBbAJb7JVV+Wtxx8AAAAI', (2, 0): 'TUFDIJYPAAA0AAAAGAAAAAQAAAAsAAAAEAAAAAAAAAAAAAAAQeYWRkhvuKQa2zPXx2EG9ugDAAAAIAEAQAAAAAEAAAAQAAIARKwAAHwAAABSSUZGJAEAAFdBVkVmbXQgEAAAAAEAAgBErAAAELECAAQAEABkYXRhAAEAAKxCy4YHAAAAAAAAAAAAAAA=', (2, 1): 'TUFDIJYPAAA0AAAAGAAAAAQAAAAsAAAAhAAAAAAAAAAAAAAAJ7hRgqWmJMVhCYPutKpHtugDAAAAIAEAYQAAAAEAAAAQAAIARKwAAHwAAABSSUZGqAEAAFdBVkVmbXQgEAAAAAEAAgBErAAAELECAAQAEABkYXRhhAEAAEufteYEAAAAVwMAAON8ZQESfIVquYOw4VE9FUnqoCHuGGUvi9+Q5MyuQr82QZWm1/Q263aUGWMwbKPrmiE9bwmbEIJt/dMdVo2K/6mJSoLrhjG309xO2odjvFuYgjysKpteeljRk55VZMwwHc/1xkVdCPcM+QXy6pNchO8A4Kt8AAAAjA==', (2, 2): 'TUFDIJYPAAA0AAAAGAAAAAQAAAAsAAAAXAIAAAAAAAAAAAAA0FWgyW9OTmO/Sb6sqq3MnugDAAAAIAEAggAAAAEAAAAQAAIARKwAAHwAAABSSUZGLAIAAFdBVkVmbXQgEAAAAAEAAgBErAAAELECAAQAEABkYXRhCAIAAJbGUwLu3v8Af7Ll/yKSsM7wPlwyxJYAADiAL1oA/vUPADPlBRkn1DNDcznxjtQsgBVo5AGV5DRxriDl9MTjzYvpDdsrujP8pSh8/xPyi35kJsBlq3oHOA90bFQ1K/z7umN1O2WEr5vlGoP2vuR/zkCHAAGVHxz+RvkjaP1jH8nPHwiz3ZvkZ/ePGEKqXqO+xKOKCMds2OfF7BSrj/LgZo+VS3t5Xm6LlBYwtOoM7ZU/vRr7CJLRx2IqoiXBq9gMaTWPqnPHyhCd1GkNi54xTdhK6c971JQmn+duDw5ykjpRHdHEIzk7ypsSR66Gijsoohiuz0rcRGfsil3xLVcQE9Jw4hW01ylhZug8HEn7LlAZrT75b6nBOozCMFliOqar+rzdUC/Xe8LbeoXvjCf+56i8Ohu0CuCJBcsiVwBkbY2t6fL74iP5ytbKw0xevQpll+1IMDUqANDRFiEu4WQAvxfmrjijA0WtmVWiBpFm0/PJ5T6kckO6OGfyfmcvDFt8C5rVWqnBnvXgazNo+zGvzypJj8lKVKGkyUJCwy6a7+26769/7UapD/xGn1etUDsrUZxx+eAhfj+t8h1aIx62IIyb3TX/VjYTtJiG+PbnIpDPum3RRaVsfYckZIhZiG4pYDPFov/RzxynYvpNsd6iNKwfd8tjmtgi+b95yio5gXsmzXbKyvKqkDCflKhO+R8gr+F5SJtfwr/nqxSDOCz9CoZ7d/62i3dRigJoGTazyFcxgCPEg8PHq/sWgq4qt264kGHLCPjEBdfxKnHsYieTnqmbP3p2sdTqRgAAskA='}
with tempfile.TemporaryDirectory() as td:
 for (ch,k),blob in FIXTURES.items():
  f=Path(td)/'frame.ape'; f.write_bytes(base64.b64decode(blob))
  n=64+k*33
  expected=b''.join(struct.pack('<H',(0 if k==0 else i//ch*73 if k==1 else i*7919)&65535) for i in range(n*ch))
  ref=run([a.ffmpeg,'-v','error','-i',str(f),'-f','s16le','-'])
  assert ref==expected
  packet=run([a.ffmpeg,'-v','error','-i',str(f),'-map','0:a:0','-c','copy','-f','data','-'])
  cmd=[a.candidate,'ape-decode','44100',str(ch),'-1']
  assert run(cmd,packet)==ref
  cases.append({'channels':ch,'blocks':n,'pcm_sha256':hashlib.sha256(ref).hexdigest()})
 for reason,broken in [('offset',packet[:4]+b'\1'+packet[5:]),('extent',packet[:3]),('crc',packet[:8]+bytes([packet[8]^32])+packet[9:]),('blocks',b'\xff'*4+packet[4:])]:
  r=subprocess.run(cmd,input=broken,capture_output=True);assert r.returncode and not r.stdout;rejected.append(reason)
print(json.dumps(dict(cases=cases,rejected=rejected,candidate=a.candidate_sha,ffmpeg=a.ffmpeg_sha)))
