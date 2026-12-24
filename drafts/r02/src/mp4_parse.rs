//! Strict bounded ISO BMFF index reader for nonfragmented stream-copy clips.
//! Preserves one codec-specific sample entry; does not decode media payload.
use super::{Edit,Kind,Movie,Result,Sample,Track};
use std::io::{Read,Seek,SeekFrom};

const MAX_MOOV:u64=64<<20;
const MAX_BOXES:usize=65_536;
const MAX_TRACKS:usize=8;
const MAX_SAMPLES:usize=1_000_000;
const MAX_STSD:usize=1<<20;
fn err(s:&str)->String{s.to_owned()}
fn be16(b:&[u8],p:usize)->Result<u16>{Ok(u16::from_be_bytes(b.get(p..p+2).ok_or_else(||err("truncated MP4 u16"))?.try_into().unwrap()))}
fn be32(b:&[u8],p:usize)->Result<u32>{Ok(u32::from_be_bytes(b.get(p..p+4).ok_or_else(||err("truncated MP4 u32"))?.try_into().unwrap()))}
fn be64(b:&[u8],p:usize)->Result<u64>{Ok(u64::from_be_bytes(b.get(p..p+8).ok_or_else(||err("truncated MP4 u64"))?.try_into().unwrap()))}
fn count(a:usize,n:usize,base:usize,len:usize)->Result<()>{if a>MAX_SAMPLES||a.checked_mul(n).and_then(|v|v.checked_add(base))!=Some(len){return Err(err("invalid MP4 table count or extent"))}Ok(())}
#[derive(Clone,Copy)]struct Atom<'a>{kind:[u8;4],raw:&'a[u8],body:&'a[u8]}
fn atoms(mut b:&[u8])->Result<Vec<Atom<'_>>>{
 let mut out=Vec::new();
 while !b.is_empty(){
  if out.len()>=MAX_BOXES||b.len()<8{return Err(err("MP4 nested atom count/extent"))}
  let size=be32(b,0)?;let kind=b[4..8].try_into().unwrap();let (n,head)=match size{0=>return Err(err("nested extends-to-end box unsupported")),1=>(usize::try_from(be64(b,8)?).map_err(|_|err("MP4 atom length overflow"))?,16),n=>(n as usize,8)};
  if n<head||n>b.len(){return Err(err("MP4 nested box exceeds parent"))}
  out.push(Atom{kind,raw:&b[..n],body:&b[head..n]});b=&b[n..];
 }
 Ok(out)
}
fn one<'a>(a:&[Atom<'a>],k:&[u8;4])->Result<Atom<'a>>{optional(a,k)?.ok_or_else(||format!("required MP4 box {:?} missing",k))}
fn optional<'a>(a:&[Atom<'a>],k:&[u8;4])->Result<Option<Atom<'a>>>{let mut x=a.iter().filter(|v|&v.kind==k);let first=x.next().copied();if x.next().is_some(){return Err(format!("duplicate MP4 box {:?}",k))}Ok(first)}
fn version(b:&[u8],v:u8)->Result<()>{if b.get(..4)!=Some(&[v,0,0,0][..]){return Err(err("unsupported MP4 full-box version/flags"))}Ok(())}
fn clock_duration(b:&[u8])->Result<(u32,u64)>{
 let (t,d)=match b.first(){Some(0)=>{version(b,0)?;(be32(b,12)?,u64::from(be32(b,16)?))},Some(1)=>{version(b,1)?;(be32(b,20)?,be64(b,24)?)},_=>return Err(err("unsupported MP4 clock version"))};
 if t==0||d==0{return Err(err("zero MP4 clock or duration"))}Ok((t,d))
}
fn track_header(b:&[u8])->Result<(u32,u64,u32,u32)>{
 let (id,du,mat)=match b.first(){Some(0)=>(be32(b,12)?,u64::from(be32(b,20)?),40),Some(1)=>(be32(b,20)?,be64(b,28)?,52),_=>return Err(err("unsupported track header version"))};
 if id==0||du==0||b.len()!=mat+44||b[1]!=0||b[2]!=0||b[3]&!15!=0||b[3]&1==0{return Err(err("unsupported disabled or malformed track header"))}
 let matrix=[0x00010000,0,0,0,0x00010000,0,0,0,0x40000000];for(i,v)in matrix.into_iter().enumerate(){if be32(b,mat+4*i)?!=v{return Err(err("track transform/rotation unsupported"))}}
 let(w,h)=(be32(b,mat+36)?,be32(b,mat+40)?);if (w|h)&0xffff!=0{return Err(err("fractional display track geometry unsupported"))}Ok((id,du,w>>16,h>>16))
}
fn local_data_ref(minf:&[Atom<'_>])->Result<()>{
 let d=atoms(one(minf,b"dinf")?.body)?;let w=one(&d,b"dref")?.body;version(w,0)?;
 if be32(w,4)?!=1{return Err(err("multiple/external data references unsupported"))}
 let r=atoms(w.get(8..).ok_or_else(||err("truncated MP4 dref"))?)?;
 if r.len()!=1||r[0].kind!=*b"url "||r[0].body!=[0,0,0,1]{return Err(err("MP4 sample data must be self-contained"))}Ok(())
}
fn descriptor<'a>(b:&mut &'a[u8],tag:u8)->Result<&'a[u8]>{
 if b.first()!=Some(&tag){return Err(err("unsupported MPEG4 descriptor type"))}*b=&b[1..];let mut len=0usize;
 for i in 0..4{let x=*b.first().ok_or_else(||err("truncated MPEG4 descriptor length"))?;*b=&b[1..];len=(len<<7)|usize::from(x&127);if x&128==0{let a=b.get(..len).ok_or_else(||err("MPEG4 descriptor bounds"))?;*b=&b[len..];return Ok(a)}if i==3{return Err(err("MPEG4 descriptor length overflow"))}}
 Err(err("invalid MPEG4 descriptor"))
}
fn aac_esds(b:&[u8])->Result<()>{
 version(b,0)?;let mut r=&b[4..];let mut es=descriptor(&mut r,3)?;
 if !r.is_empty()||es.len()<3||es[2]&0xe0!=0{return Err(err("external or dependent MPEG4 stream descriptor unsupported"))}es=&es[3..];
 let mut dec=descriptor(&mut es,4)?;
 if dec.len()<13||dec[0]!=0x40||(dec[1]>>2)!=5{return Err(err("mp4a must be explicit MPEG4 audio descriptor"))}dec=&dec[13..];
 let asc=descriptor(&mut dec,5)?;
 if asc.len()<2||asc.len()>64||!dec.is_empty(){return Err(err("unsupported AAC AudioSpecificConfig descriptor extent"))}
 let aot=asc[0]>>3;
 if aot!=2{return Err(err("only AAC-LC sample descriptions supported"))}
 if !es.is_empty(){let sl=descriptor(&mut es,6)?;if sl!=[2]||!es.is_empty(){return Err(err("unsupported AAC SL descriptor"))}}Ok(())
}
fn avc_config(b:&[u8])->Result<()>{
 if b.len()<7||b[0]!=1||b[4]&0xfc!=0xfc||b[5]&0xe0!=0xe0||b[4]&3==2{return Err(err("invalid AVCDecoderConfigurationRecord"))}
 let mut pos=6;let sps=usize::from(b[5]&31);if sps==0{return Err(err("missing AVC SPS"))}
 for _ in 0..sps{let n=usize::from(be16(b,pos)?);pos+=2;if n==0||n>b.len().saturating_sub(pos)||b[pos]&31!=7{return Err(err("invalid AVC SPS extent"))}pos+=n}
 let pps=usize::from(*b.get(pos).ok_or_else(||err("missing AVC PPS count"))?);pos+=1;if pps==0{return Err(err("missing AVC PPS"))}
 for _ in 0..pps{let n=usize::from(be16(b,pos)?);pos+=2;if n==0||n>b.len().saturating_sub(pos)||b[pos]&31!=8{return Err(err("invalid AVC PPS extent"))}pos+=n}
 // High profile AVC extensions, when present, are preserved in stsd.
 if pos<b.len(){if !matches!(b[1],100|110|122|144|244|44|83|86|118|128|138|139|134|135)||b.len()-pos<4{return Err(err("unsupported AVC configuration tail"))}
  if b[pos]&0xfc!=0xfc||b[pos+1]&0xf8!=0xf8||b[pos+2]&0xf8!=0xf8{return Err(err("invalid AVC extension reserved bits"))}let n=usize::from(b[pos+3]);pos+=4;
  for _ in 0..n{let len=usize::from(be16(b,pos)?);pos+=2;if len==0||len>b.len().saturating_sub(pos){return Err(err("invalid AVC SPS extension extent"))}pos+=len}
 }if pos!=b.len(){return Err(err("AVC configuration trailing bytes"))}Ok(())
}
fn hevc_config(b:&[u8])->Result<()>{
 if b.len()<23||b[0]!=1||b[21]&3==2{return Err(err("invalid HEVCDecoderConfigurationRecord"))}
 let mut p=23;let mut seen=[false;3];for _ in 0..b[22]{let typ=*b.get(p).ok_or_else(||err("truncated HEVC array"))?&63;p+=1;let n=be16(b,p)?;p+=2;if n==0{return Err(err("empty HEVC configuration array"))}
  if (32..=34).contains(&typ){seen[(typ-32)as usize]=true}
  for _ in 0..n{let z=usize::from(be16(b,p)?);p+=2;if z<2||z>b.len().saturating_sub(p)||(b[p]>>1)&63!=typ{return Err(err("HEVC array NAL extent/type mismatch"))}p+=z}
 }
 if p!=b.len()||!seen.into_iter().all(|v|v){return Err(err("HEVC config incomplete or trailing bytes"))}Ok(())
}
fn sample_description(a:Atom<'_>,kind:Kind,w:u32,h:u32)->Result<Vec<u8>>{
 if a.raw.len()>MAX_STSD||a.raw.len()!=a.body.len()+8{return Err(err("MP4 stsd unsupported header or size"))}
 let b=a.body;version(b,0)?;if be32(b,4)?!=1{return Err(err("MP4 requires exactly one sample description"))}
 let entries=atoms(b.get(8..).ok_or_else(||err("truncated MP4 stsd"))?)?;if entries.len()!=1{return Err(err("MP4 sample description count mismatch"))}
 let e=entries[0];let z=e.body;if e.raw.len()!=z.len()+8||z.get(..6)!=Some(&[0;6])||be16(z,6)?!=1{return Err(err("MP4 external/invalid sample entry"))}
 let child=match kind{
  Kind::Video=>{if !matches!(&e.kind,b"avc1"|b"hvc1")||z.len()<78{return Err(err("only AVC/HEVC visual sample entries supported"))}
   if u32::from(be16(z,24)?)!=w||u32::from(be16(z,26)?)!=h||w==0||h==0{return Err(err("MP4 coded/display geometry mismatch"))}78},
  Kind::Audio=>{if e.kind!=*b"mp4a"||z.len()<28||be16(z,8)?!=0||be16(z,16)?==0||be32(z,24)?==0{return Err(err("only version-zero AAC audio sample entries supported"))}28}
 };
 let boxes=atoms(&z[child..])?;
 for v in &boxes{if !matches!(&v.kind,b"avcC"|b"hvcC"|b"esds"|b"pasp"|b"colr"|b"clap"|b"btrt"|b"fiel"|b"gama"|b"chan"){return Err(err("unsupported or encrypted sample entry extension"))}}
 match kind{
  Kind::Video if matches!(&e.kind,b"avc1")=>{avc_config(one(&boxes,b"avcC")?.body)?;if optional(&boxes,b"hvcC")?.is_some()||optional(&boxes,b"esds")?.is_some(){return Err(err("mixed sample entry codec configuration"))}},
  Kind::Video=>{hevc_config(one(&boxes,b"hvcC")?.body)?;if optional(&boxes,b"avcC")?.is_some()||optional(&boxes,b"esds")?.is_some(){return Err(err("mixed sample entry codec configuration"))}},
  Kind::Audio=>{aac_esds(one(&boxes,b"esds")?.body)?;if optional(&boxes,b"avcC")?.is_some()||optional(&boxes,b"hvcC")?.is_some(){return Err(err("mixed sample entry codec configuration"))}}
 }Ok(a.raw.to_vec())
}
fn sample_sizes(b:&[u8],permit:usize)->Result<Vec<u32>>{
 version(b,0)?;let n=be32(b,8)? as usize;if n==0||n>permit{return Err(err("MP4 sample count exceeds cap or empty track"))}let sz=be32(b,4)?;
 if sz!=0{count(n,0,12,b.len())?;Ok(vec![sz;n])}
 else{count(n,4,12,b.len())?;let mut v=Vec::with_capacity(n);for i in 0..n{let z=be32(b,12+4*i)?;if z==0{return Err(err("MP4 zero-sized sample unsupported"))}v.push(z)}Ok(v)}
}
fn decode_times(b:&[u8],samples:&mut[Sample])->Result<u64>{
 version(b,0)?;let n=be32(b,4)? as usize;count(n,8,8,b.len())?;let(mut at,mut dts)=(0usize,0u64);
 for i in 0..n{let c=be32(b,8+8*i)? as usize;let du=be32(b,12+8*i)?;if c==0||du==0||c>samples.len()-at{return Err(err("invalid MP4 stts run"))}
  for s in &mut samples[at..at+c]{s.dts=dts;s.duration=du;dts=dts.checked_add(u64::from(du)).ok_or_else(||err("MP4 DTS overflow"))?}at+=c;
 }
 if at!=samples.len(){return Err(err("MP4 stts sample count mismatch"))}Ok(dts)
}
fn composition_times(b:&[u8],samples:&mut[Sample])->Result<()>{
 let v=*b.first().ok_or_else(||err("truncated MP4 ctts"))?;if v>1{return Err(err("unsupported MP4 ctts version"))}version(b,v)?;let n=be32(b,4)? as usize;count(n,8,8,b.len())?;let mut at=0;
 for i in 0..n{let c=be32(b,8+i*8)? as usize;let x=be32(b,12+i*8)?;let x=if v==0{i64::from(x)}else{i64::from(x as i32)};if c==0||c>samples.len()-at{return Err(err("invalid MP4 ctts sample run"))}
  for s in &mut samples[at..at+c]{s.cts_offset=x;let t=i64::try_from(s.dts).map_err(|_|err("MP4 DTS exceeds signed tick range"))?;t.checked_add(x).and_then(|v|v.checked_add(i64::from(s.duration))).ok_or_else(||err("MP4 PTS overflow"))?;}at+=c
 }if at!=samples.len(){return Err(err("MP4 ctts sample count mismatch"))}Ok(())
}
fn sync_samples(b:&[u8],samples:&mut[Sample])->Result<()>{
 version(b,0)?;let n=be32(b,4)? as usize;count(n,4,8,b.len())?;for s in samples.iter_mut(){s.sync=false}let mut prev=0;
 for i in 0..n{let x=be32(b,8+i*4)? as usize;if x==0||x<=prev||x>samples.len(){return Err(err("invalid MP4 stss sample number"))}samples[x-1].sync=true;prev=x}Ok(())
}
fn offsets(stbl:&[Atom<'_>],samples:&mut[Sample],mdat:&[(u64,u64)])->Result<()>{
 let (b,unit)=match(optional(stbl,b"stco")?,optional(stbl,b"co64")?){(Some(a),None)=>(a.body,4),(None,Some(a))=>(a.body,8),_=>return Err(err("MP4 requires one stco or co64"))};
 version(b,0)?;let chunks=be32(b,4)? as usize;count(chunks,unit,8,b.len())?;if chunks==0||chunks>samples.len(){return Err(err("invalid MP4 chunk count"))}
 let sc=one(stbl,b"stsc")?.body;version(sc,0)?;let n=be32(sc,4)? as usize;count(n,12,8,sc.len())?;if n==0||n>chunks{return Err(err("invalid MP4 stsc count"))}
 let mut runs=Vec::with_capacity(n);let mut prev=0;
 for i in 0..n{let first=be32(sc,8+i*12)? as usize;let count=be32(sc,12+i*12)? as usize;if first<=prev||first>chunks||i==0&&first!=1||count==0||be32(sc,16+i*12)?!=1{return Err(err("invalid MP4 stsc mapping"))}runs.push((first,count));prev=first}
 let(mut ri,mut si)=(0,0);for ch in 1..=chunks{
  if ri+1<runs.len()&&runs[ri+1].0==ch{ri+=1}let n=runs[ri].1;if n>samples.len()-si{return Err(err("MP4 stsc maps too many samples"))}
  let mut off=if unit==4{u64::from(be32(b,8+(ch-1)*unit)?)}else{be64(b,8+(ch-1)*unit)?};
  let bound=mdat.iter().find(|&&(lo,hi)|off>=lo&&off<hi).map(|&(_,hi)|hi).ok_or_else(||err("MP4 chunk offset outside mdat"))?;
  for s in &mut samples[si..si+n]{let end=off.checked_add(u64::from(s.size)).ok_or_else(||err("MP4 sample offset overflow"))?;if end>bound{return Err(err("MP4 sample crosses mdat extent"))}s.offset=off;off=end;}
  si+=n;
 }
 if si!=samples.len(){return Err(err("MP4 stsc sample count mismatch"))}Ok(())
}
fn edits(a:&[Atom<'_>],tk_duration:u64)->Result<Vec<Edit>>{
 let Some(ed)=optional(a,b"edts")?else{return Ok(Vec::new())};let c=atoms(ed.body)?;if c.len()!=1{return Err(err("unsupported MP4 edit list extension"))}
 let b=one(&c,b"elst")?.body;let v=*b.first().ok_or_else(||err("truncated MP4 elst"))?;if v>1{return Err(err("unsupported MP4 elst version"))}version(b,v)?;
 let n=be32(b,4)? as usize;let unit=if v==0{12}else{20};count(n,unit,8,b.len())?;if !(1..=2).contains(&n){return Err(err("only one media edit and optional leading empty edit supported"))}
 let mut out=Vec::new();let mut sum=0u64;
 for i in 0..n{let p=8+i*unit;let(du,mt,rate)=if v==0{(u64::from(be32(b,p)?),i64::from(be32(b,p+4)? as i32),be32(b,p+8)?)}else{(be64(b,p)?,be64(b,p+8)? as i64,be32(b,p+16)?)};
  if du==0||rate!=0x10000||if i+1==n{mt<0}else{mt!=-1}{return Err(err("unsupported non-unit or nonlinear MP4 edit"))}sum=sum.checked_add(du).ok_or_else(||err("MP4 edit duration overflow"))?;out.push(Edit{segment_duration:du,media_time:mt})
 }
 if sum!=tk_duration{return Err(err("MP4 edit duration differs from track duration"))}Ok(out)
}
fn validate_groups(st:&[Atom<'_>],kind:Kind,samples:&[Sample])->Result<()>{
 if let Some(a)=optional(st,b"sdtp")?{
  let b=a.body;version(b,0)?;if b.len()!=4+samples.len(){return Err(err("MP4 sdtp extent mismatch"))}
  // Reference and disposable flags are not needed for stream-copy, but
  // reserved values or a sync sample marked as depending on another sample
  // contradict the admitted random-access contract.
  for(s,&d)in samples.iter().zip(&b[4..]){if d&0xc0!=0||(d>>4)&3==3||(d>>2)&3==3||d&3==3||s.sync&&((d>>4)&3==1){return Err(err("unsupported MP4 sample dependency flags"))}}
 }
 match (optional(st,b"sgpd")?,optional(st,b"sbgp")?){
  (None,None)=>Ok(()),
  (Some(desc),Some(map)) if kind==Kind::Audio=>{
   let b=desc.body;version(b,1)?;
   // One v1 roll group, fixed length two, signed distance -1. Every AAC
   // packet is a member. Planner admits one preceding packet as preroll.
   if b.len()!=18||b.get(4..8)!=Some(b"roll")||be32(b,8)?!=2||be32(b,12)?!=1||be16(b,16)?!=0xffff{return Err(err("unsupported AAC roll group descriptor"))}
   let b=map.body;version(b,0)?;if b.len()!=20||b.get(4..8)!=Some(b"roll")||be32(b,8)?!=1||be32(b,12)? as usize!=samples.len()||be32(b,16)?!=1{return Err(err("unsupported AAC roll group mapping"))}Ok(())
  },_=>Err(err("unsupported MP4 sample grouping")),
 }
}
fn sync_nal_config(t:&Track)->Result<(bool,usize)>{
 let st=atoms(&t.stsd)?;let a=one(&st,b"stsd")?;let e=atoms(&a.body[8..])?[0];let c=atoms(&e.body[78..])?;
 if matches!(&e.kind,b"avc1"){Ok((false,usize::from(one(&c,b"avcC")?.body[4]&3)+1))}
 else{Ok((true,usize::from(one(&c,b"hvcC")?.body[21]&3)+1))}
}
fn validate_sync<R:Read+Seek>(input:&mut R,t:&Track)->Result<()>{
 if t.kind!=Kind::Video{return Ok(())}let(hevc,ls)=sync_nal_config(t)?;let mut total=0usize;
 for s in &t.samples{
  if s.size>64*1024*1024{return Err(err("MP4 sync sample inspection cap"))}
  let(mut p,mut vcl,mut count)=(0u64,false,0usize);let end=u64::from(s.size);
  while p<end{
   count+=1;total+=1;if count>65536||total>4_000_000{return Err(err("MP4 sync NAL count cap"))}
   let hdr=if hevc{2}else{1};if end-p<(ls+hdr)as u64{return Err(err("MP4 sync NAL header truncated"))}
   input.seek(SeekFrom::Start(s.offset+p)).map_err(|e|e.to_string())?;
   let mut b=[0u8;6];input.read_exact(&mut b[..ls+hdr]).map_err(|e|e.to_string())?;
   let mut n=0u64;for x in &b[..ls]{n=(n<<8)|u64::from(*x)}p+=ls as u64;
   if n<hdr as u64||n>end-p{return Err(err("MP4 sync NAL length out of sample"))}
   if b[ls]&0x80!=0{return Err(err("MP4 sync NAL forbidden bit"))}
   if hevc{
    let typ=(b[ls]>>1)&63;if b[ls+1]&7==0{return Err(err("HEVC sync invalid temporal ID"))}
    if (32..=34).contains(&typ){return Err(err("hvc1 in-band parameter set unsupported"))}
    if typ<32{if s.sync&&!matches!(typ,19|20){return Err(err("HEVC sync sample not IDR (CRA/BLA unsupported)"))}vcl=true}
   }else{let typ=b[ls]&31;if typ==0||typ>=24{return Err(err("unsupported AVC sync NAL type"))}
    if matches!(typ,7|8|13|15){return Err(err("avc1 in-band parameter set unsupported"))}
    if matches!(typ,1..=5|19..=21){if s.sync&&typ!=5{return Err(err("AVC sync sample not IDR"))}vcl=true}
   }
   p+=n;
  }
  if !vcl{return Err(err("MP4 video sample missing VCL picture"))}
 }Ok(())
}
fn track(b:&[u8],mdat:&[(u64,u64)],movie_duration:u64,permit:usize)->Result<Track>{
 let a=atoms(b)?;let(id,du,w,h)=track_header(one(&a,b"tkhd")?.body)?;if du>movie_duration{return Err(err("MP4 track exceeds movie duration"))}
 let ed=edits(&a,du)?;
 let m=atoms(one(&a,b"mdia")?.body)?;let(ts,media_du)=clock_duration(one(&m,b"mdhd")?.body)?;
 let hd=one(&m,b"hdlr")?.body;version(hd,0)?;let kind=match hd.get(8..12){Some(b"vide")=>Kind::Video,Some(b"soun")=>Kind::Audio,_=>return Err(err("unsupported MP4 track kind"))};
 if kind==Kind::Audio&&(w!=0||h!=0){return Err(err("MP4 audio display geometry"))}
 let mi=atoms(one(&m,b"minf")?.body)?;local_data_ref(&mi)?;
 let st=atoms(one(&mi,b"stbl")?.body)?;
 for x in &st{match &x.kind{b"stsd"|b"stts"|b"stsc"|b"stsz"|b"stco"|b"co64"|b"ctts"|b"stss"|b"sdtp"=>{},b"sgpd"|b"sbgp"=>{},_=>return Err(err("unsupported MP4 sample table/encryption"))}}
 let desc=sample_description(one(&st,b"stsd")?,kind,w,h)?;
 let mut samples:Vec<_>=sample_sizes(one(&st,b"stsz")?.body,permit)?.into_iter().map(|size|Sample{offset:0,size,dts:0,duration:0,cts_offset:0,sync:true}).collect();
 let dt=decode_times(one(&st,b"stts")?.body,&mut samples)?;if dt!=media_du||dt>i64::MAX as u64{return Err(err("MP4 media duration mismatch or overflow"))}
 if let Some(x)=optional(&st,b"ctts")?{composition_times(x.body,&mut samples)?;}
 if let Some(x)=optional(&st,b"stss")?{sync_samples(x.body,&mut samples)?;}
 validate_groups(&st,kind,&samples)?;
 if kind==Kind::Video&&!samples.iter().any(|s|s.sync){return Err(err("MP4 video contains no sync sample"))}
 if kind==Kind::Audio&&samples.iter().any(|s|!s.sync||s.cts_offset!=0){return Err(err("unsupported AAC dependencies/CTTS"))}
 offsets(&st,&mut samples,mdat)?;
 if ed.last().is_some_and(|x|x.media_time>=dt as i64){return Err(err("MP4 edit media start beyond track"))}
 Ok(Track{id,kind,timescale:ts,width:w,height:h,stsd:desc,samples,edits:ed})
}
pub fn read_movie<R:Read+Seek>(input:&mut R)->Result<Movie>{
 let size=input.seek(SeekFrom::End(0)).map_err(|e|e.to_string())?;
 let(mut at,mut boxes)=(0u64,0usize);let mut mdat=Vec::new();let mut moov=None;let mut ftyp=false;
 while at<size{
  boxes+=1;if boxes>4096||size-at<8{return Err(err("MP4 top-level box count/extent"))}
  input.seek(SeekFrom::Start(at)).map_err(|e|e.to_string())?;let mut head=[0;16];input.read_exact(&mut head[..8]).map_err(|e|e.to_string())?;
  let z=be32(&head,0)?;let kind:[u8;4]=head[4..8].try_into().unwrap();
  let (n,h)=match z{0=>(size-at,8),1=>{input.read_exact(&mut head[8..]).map_err(|e|e.to_string())?;(be64(&head,8)?,16)},v=>(u64::from(v),8)};
  if n<h||n>size-at{return Err(err("MP4 top-level box exceeds input"))}let end=at+n;
  match &kind{b"moof"|b"mfra"|b"sidx"=>return Err(err("fragmented/indexed MP4 unsupported")),
   b"ftyp"=>{if ftyp||n<h+8||n>4096{return Err(err("invalid MP4 ftyp"))}ftyp=true},
   b"mdat"=>{if n==h{return Err(err("empty MP4 mdat"))}mdat.push((at+h,end));},
   b"moov"=>{if moov.is_some()||n-h>MAX_MOOV{return Err(err("multiple or oversized MP4 moov"))}let mut b=vec![0;(n-h)as usize];input.read_exact(&mut b).map_err(|e|e.to_string())?;moov=Some(b);},_=>{}
  }at=end;
 }
 if !ftyp||mdat.is_empty(){return Err(err("missing MP4 ftyp/mdat"))}let b=moov.ok_or_else(||err("missing MP4 moov"))?;let a=atoms(&b)?;
 if optional(&a,b"mvex")?.is_some(){return Err(err("fragmented MP4 movie unsupported"))}let mv=one(&a,b"mvhd")?.body;let(timescale,duration)=clock_duration(mv)?;let mat=if mv[0]==0{36}else{48};let matrix=[0x00010000,0,0,0,0x00010000,0,0,0,0x40000000];for(i,v)in matrix.into_iter().enumerate(){if be32(mv,mat+4*i)?!=v{return Err(err("movie transform unsupported"))}}
 let mut tracks=Vec::new();let mut left=MAX_SAMPLES;let mut spans=Vec::new();
 for x in a.iter().filter(|x|x.kind==*b"trak"){
  if tracks.len()>=MAX_TRACKS{return Err(err("MP4 track cap"))}let t=track(x.body,&mdat,duration,left)?;if tracks.iter().any(|v:&Track|v.id==t.id){return Err(err("duplicate MP4 track ID"))}
  validate_sync(input,&t)?;left-=t.samples.len();for s in &t.samples{spans.push((s.offset,s.offset+u64::from(s.size)))}tracks.push(t);
 }
 if tracks.is_empty(){return Err(err("MP4 has no supported tracks"))}spans.sort_unstable();if spans.windows(2).any(|x|x[0].1>x[1].0){return Err(err("MP4 sample byte extents overlap"))}
 Ok(Movie{timescale,duration,tracks})
}
#[cfg(test)]mod tests{
 use super::*;
 #[test]fn atom_bounds(){assert!(atoms(&[0,0,0,8,b'f',b'r',b'e',b'e']).is_ok());assert!(atoms(&[0,0,0,9,b'f',b'r',b'e',b'e']).is_err());assert!(atoms(&[0,0,0,0,b'f',b'r',b'e',b'e']).is_err());}
 #[test]fn table_counts_and_overflow(){let mut b=vec![0;12];b[7]=4;b[11]=2;assert_eq!(sample_sizes(&b,2).unwrap(),vec![4,4]);assert!(sample_sizes(&b,1).is_err());let mut samples=vec![Sample{offset:0,size:1,dts:0,duration:0,cts_offset:0,sync:true};2];let mut t=vec![0,0,0,0,0,0,0,1,0,0,0,2,0,0,0,3];assert_eq!(decode_times(&t,&mut samples).unwrap(),6);t[11]=3;assert!(decode_times(&t,&mut samples).is_err());}
 #[test]fn signed_ctts(){let mut s=[Sample{offset:0,size:4,dts:2,duration:3,cts_offset:0,sync:true}];let b=[1,0,0,0,0,0,0,1,0,0,0,1,255,255,255,255];composition_times(&b,&mut s).unwrap();assert_eq!(s[0].cts_offset,-1)}
}
