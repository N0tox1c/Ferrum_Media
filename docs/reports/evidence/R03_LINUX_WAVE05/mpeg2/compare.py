from pathlib import Path
import subprocess as S, json, hashlib
w=Path('/tmp/r03-wave05-extra'); native=Path('/tmp/target-r03-extra/debug/fm-codec-fixture'); h=lambda b:hashlib.sha256(b).hexdigest()
def decode_hexdump(x):
 return bytes.fromhex(''.join(i.split(': ',1)[1].split('  ')[0] for i in x.splitlines() if i))
receipt={'profile':'mpeg2video dump_extra MPEG2 Main@Main, 5-packet 32x32 yuv420p; source in/stripped Matroska; only payload comparison','cases':[]}
for f in ['in','stripped']:
 j=json.loads((w/('packets.json' if f=='in' else 'stripped.json')).read_text());extra=decode_hexdump(j['streams'][0]['extradata'])
 for frequency in ['keyframe','all']:
  refs=[x.split(',') for x in (w/(f+'.'+frequency+'.framehash')).read_text().splitlines() if not x.startswith('#')]; assert len(refs)==len(j['packets'])==5
  accumulated=b''
  for i,(p,r) in enumerate(zip(j['packets'],refs)):
   source=decode_hexdump(p['data'])
   expected_size=int(r[4]);expected_hash=r[5].strip()
   res=S.run([native,'mpeg2-dump-extra',('key' if frequency=='keyframe' else 'all'),str(int('K' in p['flags']))],input=len(extra).to_bytes(4,'big')+extra+source,stdout=S.PIPE,stderr=S.PIPE,check=True)
   assert (len(res.stdout),h(res.stdout))==(expected_size,expected_hash)
   accumulated+=res.stdout
   receipt['cases'].append(dict(source=f,frequency=frequency,index=i,input=h(source),output=expected_hash,length=expected_size))
  assert accumulated==(w/(f+'.'+frequency+'.m2v')).read_bytes()
(w/'verified.json').write_text(json.dumps(receipt,sort_keys=True,indent=2)+'\n');print('PASS',len(receipt['cases']),'independent per-packet comparisons, 4 raw mux aggregate byte equality checks')
