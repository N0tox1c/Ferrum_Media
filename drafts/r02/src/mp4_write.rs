//! Bounded, seekable-source, non-fragmented stream-copy MP4 writer.
//! Rebuild basic track/movie metadata and sample tables; preserve the complete
//! admitted stsd byte-for-byte. One contiguous chunk per retained track; this
//! is a correctness-first non-interleaved file profile, not a streaming mux.
use super::{ClipPlan,Kind,Movie,Result,Sample,Track,TrackPlan};
use std::io::{Read,Seek,SeekFrom,Write};
use std::collections::BTreeSet;

const MAX_TRACKS:usize=16;
const MAX_SAMPLES:usize=1_000_000;
const MAX_STSD:usize=1<<20;
const MAX_MOOV:usize=64<<20;
const COPY_BYTES:usize=64<<10;

fn fail(m:&str)->String{m.to_owned()}
fn be16(b:&mut Vec<u8>,n:u16){b.extend_from_slice(&n.to_be_bytes())}
fn be32(b:&mut Vec<u8>,n:u32){b.extend_from_slice(&n.to_be_bytes())}
fn be64(b:&mut Vec<u8>,n:u64){b.extend_from_slice(&n.to_be_bytes())}
fn count(n:usize)->Result<u32>{u32::try_from(n).map_err(|_|fail("MP4 table count overflow"))}
fn atom(typ:[u8;4],body:Vec<u8>)->Result<Vec<u8>>{
 let n=body.len().checked_add(8).ok_or_else(||fail("MP4 box size overflow"))?;
 if n>MAX_MOOV{return Err(fail("MP4 metadata box size cap"));}
 let mut b=Vec::with_capacity(n);be32(&mut b,count(n)?);b.extend_from_slice(&typ);b.extend_from_slice(&body);Ok(b)
}
fn full(version:u8,flags:u32)->Vec<u8>{vec![version, (flags>>16) as u8,(flags>>8) as u8,flags as u8]}
fn child(parent:&mut Vec<u8>,typ:[u8;4],body:Vec<u8>)->Result<()>{append(parent,&atom(typ,body)?)}
fn append(parent:&mut Vec<u8>,b:&[u8])->Result<()>{
 if parent.len().checked_add(b.len()).is_none_or(|n|n>MAX_MOOV){return Err(fail("MP4 metadata size cap"))}
 parent.extend_from_slice(b);Ok(())
}
fn matrix(b:&mut Vec<u8>){for n in [0x10000u32,0,0,0,0x10000,0,0,0,0x40000000]{be32(b,n)}}
fn u32_at(b:&[u8],p:usize)->Result<u32>{
 b.get(p..p.checked_add(4).ok_or_else(||fail("MP4 stsd extent"))?).map(|x|u32::from_be_bytes(x.try_into().expect("four bytes"))).ok_or_else(||fail("MP4 stsd short"))
}
fn valid_stsd(t:&Track)->Result<()>{
 let b=&t.stsd;
 if !(24..=MAX_STSD).contains(&b.len())||u32_at(b,0)? as usize!=b.len()||b.get(4..8)!=Some(b"stsd")||u32_at(b,8)?!=0||u32_at(b,12)?!=1||u32_at(b,16)? as usize!=b.len()-16{return Err(fail("MP4 requires one complete stsd sample description"))}
 let typ=b.get(20..24).ok_or_else(||fail("MP4 sample entry type"))?;
 let (okay,min)=match t.kind{Kind::Video=>(matches!(typ,b"avc1"|b"avc3"|b"hvc1"|b"hev1"),86usize+16),Kind::Audio=>(typ==b"mp4a",36usize+16)};
 if !okay||b.len()<min||b.get(30..32)!=Some(&[0,1]){return Err(fail("MP4 unsupported sample description or external data reference"))}
 Ok(())
}
struct Selected<'a>{track:&'a Track,edit:&'a TrackPlan,samples:&'a[Sample],media_duration:u64,payload_len:u64}
fn select<'a>(movie:&'a Movie,plan:&'a ClipPlan,file_size:u64)->Result<Vec<Selected<'a>>>{
 if movie.timescale==0||plan.movie_timescale!=movie.timescale||plan.duration==0||plan.actual_start.checked_add(plan.duration).is_none_or(|e|e>movie.duration)||plan.tracks.is_empty()||plan.tracks.len()>MAX_TRACKS||movie.tracks.len()>MAX_TRACKS{return Err(fail("MP4 clip/movie bounds"))}
 let mut indexes=BTreeSet::new();let mut ids=BTreeSet::new();let mut total=0usize;let mut selected=Vec::new();let mut ranges=Vec::new();
 for p in &plan.tracks{
  let t=movie.tracks.get(p.track_index).ok_or_else(||fail("MP4 plan track index"))?;
  if !indexes.insert(p.track_index)||t.id==0||t.id==u32::MAX||!ids.insert(t.id)||t.timescale==0{return Err(fail("MP4 invalid or duplicate track identity"))}
  if p.media_time<0||p.segment_duration==0||p.empty_duration.checked_add(p.segment_duration)!=Some(plan.duration){return Err(fail("MP4 invalid clip edit duration or offset"))}
  if t.kind==Kind::Video&&(t.width==0||t.height==0||t.width>u16::MAX as u32||t.height>u16::MAX as u32){return Err(fail("MP4 video dimensions out of range"))}
  if t.kind==Kind::Audio&&(t.width!=0||t.height!=0){return Err(fail("MP4 audio geometry must be zero"))}
  valid_stsd(t)?;
  let samples=t.samples.get(p.first..p.end).filter(|s|!s.is_empty()).ok_or_else(||fail("MP4 empty or invalid sample interval"))?;
  total=total.checked_add(samples.len()).filter(|n|*n<=MAX_SAMPLES).ok_or_else(||fail("MP4 selected sample count cap"))?;
  if t.kind==Kind::Video&&!samples[0].sync{return Err(fail("MP4 video must start on sync sample"))}
  let first_dts=samples[0].dts;let mut next=first_dts;let mut payload=0u64;let mut min_pts=i128::MAX;let mut max_end=i128::MIN;let signed_ctts=samples.iter().any(|s|s.cts_offset<0);
  for s in samples{
   if s.duration==0||s.size==0||s.dts!=next{return Err(fail("MP4 samples must have contiguous DTS and positive size/duration"))}
   if signed_ctts {i32::try_from(s.cts_offset).map_err(|_|fail("MP4 signed CTTS range"))?;}else{u32::try_from(s.cts_offset).map_err(|_|fail("MP4 unsigned CTTS range"))?;}
   if t.kind==Kind::Audio&&s.cts_offset!=0{return Err(fail("MP4 audio composition offsets unsupported"))}
   let end=s.offset.checked_add(u64::from(s.size)).filter(|n|*n<=file_size).ok_or_else(||fail("MP4 sample outside input"))?;
   ranges.push((s.offset,end));
   payload=payload.checked_add(u64::from(s.size)).ok_or_else(||fail("MP4 payload size overflow"))?;
   next=next.checked_add(u64::from(s.duration)).ok_or_else(||fail("MP4 DTS overflow"))?;
   let pts=i128::from(s.dts-first_dts)+i128::from(s.cts_offset);min_pts=min_pts.min(pts);max_end=max_end.max(pts+i128::from(s.duration));
  }
  // Exact rational comparison, not rounded floating point. Edit may trim
  // leading/trailing packet presentation while retaining complete decode GOP.
  let start=i128::from(p.media_time);let span=i128::from(p.segment_duration)*i128::from(t.timescale);
  if start<min_pts||start*i128::from(plan.movie_timescale)+span>max_end*i128::from(plan.movie_timescale){return Err(fail("MP4 edit lies outside selected presentation extent"))}
  selected.push(Selected{track:t,edit:p,samples,media_duration:next-first_dts,payload_len:payload});
 }
 ranges.sort_unstable();if ranges.windows(2).any(|p|p[0].1>p[1].0){return Err(fail("MP4 selected samples overlap in source"))}
 Ok(selected)
}
fn ftyp()->Result<Vec<u8>>{let mut b=Vec::new();b.extend_from_slice(b"isom");be32(&mut b,0x200);b.extend_from_slice(b"isomiso6mp41");atom(*b"ftyp",b)}
fn mvhd(scale:u32,duration:u64,next_id:u32)->Vec<u8>{
 let mut b=full(1,0);be64(&mut b,0);be64(&mut b,0);be32(&mut b,scale);be64(&mut b,duration);be32(&mut b,0x10000);be16(&mut b,0x100);b.extend_from_slice(&[0;10]);matrix(&mut b);b.extend_from_slice(&[0;24]);be32(&mut b,next_id);b
}
fn tkhd(s:&Selected<'_>,duration:u64)->Vec<u8>{
 let t=s.track;let mut b=full(1,7);be64(&mut b,0);be64(&mut b,0);be32(&mut b,t.id);be32(&mut b,0);be64(&mut b,duration);b.extend_from_slice(&[0;8]);be16(&mut b,0);be16(&mut b,0);be16(&mut b,if t.kind==Kind::Audio{0x100}else{0});be16(&mut b,0);matrix(&mut b);be32(&mut b,t.width<<16);be32(&mut b,t.height<<16);b
}
fn mdhd(s:&Selected<'_>)->Vec<u8>{
 let mut b=full(1,0);be64(&mut b,0);be64(&mut b,0);be32(&mut b,s.track.timescale);be64(&mut b,s.media_duration);be16(&mut b,0x55c4);be16(&mut b,0);b
}
fn hdlr(k:Kind)->Vec<u8>{
 let mut b=full(0,0);be32(&mut b,0);b.extend_from_slice(if k==Kind::Video{b"vide"}else{b"soun"});b.extend_from_slice(&[0;12]);b.extend_from_slice(if k==Kind::Video{b"VideoHandler\0"}else{b"SoundHandler\0"});b
}
fn edts(s:&Selected<'_>)->Result<Vec<u8>>{
 let p=s.edit;let mut b=full(1,0);be32(&mut b,if p.empty_duration>0{2}else{1});
 if p.empty_duration>0{be64(&mut b,p.empty_duration);be64(&mut b,u64::MAX);be32(&mut b,0x10000);}
 be64(&mut b,p.segment_duration);be64(&mut b,p.media_time as u64);be32(&mut b,0x10000);
 atom(*b"elst",b)
}
fn dinf()->Result<Vec<u8>>{let mut b=full(0,0);be32(&mut b,1);child(&mut b,*b"url ",full(0,1))?;atom(*b"dref",b)}
fn rle<T:Copy+PartialEq>(values:impl Iterator<Item=T>)->Result<Vec<(u32,T)>>{
 let mut runs:Vec<(u32,T)>=Vec::new();
 for v in values{match runs.last_mut(){Some((n,last)) if *last==v=>*n=n.checked_add(1).ok_or_else(||fail("MP4 sample run overflow"))?,_=>runs.push((1,v))}}
 Ok(runs)
}
fn stbl(s:&Selected<'_>,offset:u64)->Result<Vec<u8>>{
 let mut b=Vec::new();append(&mut b,&s.track.stsd)?;
 let times=rle(s.samples.iter().map(|x|x.duration))?;let mut stts=full(0,0);be32(&mut stts,count(times.len())?);for (n,d) in times{be32(&mut stts,n);be32(&mut stts,d)}child(&mut b,*b"stts",stts)?;
 if s.samples.iter().any(|x|x.cts_offset!=0){
  let signed=s.samples.iter().any(|x|x.cts_offset<0);
  let runs=rle(s.samples.iter().map(|x|x.cts_offset))?;let mut ctts=full(u8::from(signed),0);be32(&mut ctts,count(runs.len())?);
  for (n,d) in runs{be32(&mut ctts,n);be32(&mut ctts,if signed{i32::try_from(d).map_err(|_|fail("MP4 signed CTTS range"))? as u32}else{u32::try_from(d).map_err(|_|fail("MP4 unsigned CTTS range"))?})}
  child(&mut b,*b"ctts",ctts)?;
 }
 let mut stsc=full(0,0);be32(&mut stsc,1);be32(&mut stsc,1);be32(&mut stsc,count(s.samples.len())?);be32(&mut stsc,1);child(&mut b,*b"stsc",stsc)?;
 let mut stsz=full(0,0);be32(&mut stsz,0);be32(&mut stsz,count(s.samples.len())?);for x in s.samples{be32(&mut stsz,x.size)}child(&mut b,*b"stsz",stsz)?;
 let mut co64=full(0,0);be32(&mut co64,1);be64(&mut co64,offset);child(&mut b,*b"co64",co64)?;
 if s.track.kind==Kind::Video{
  let mut stss=full(0,0);be32(&mut stss,count(s.samples.iter().filter(|x|x.sync).count())?);
  for (i,p) in s.samples.iter().enumerate(){if p.sync{be32(&mut stss,count(i+1)?);}}
  child(&mut b,*b"stss",stss)?;
 }
 Ok(b)
}
fn minf(s:&Selected<'_>,offset:u64)->Result<Vec<u8>>{
 let mut b=Vec::new();
 if s.track.kind==Kind::Video{let mut vmhd=full(0,1);vmhd.extend_from_slice(&[0;8]);child(&mut b,*b"vmhd",vmhd)?;}else{let mut smhd=full(0,0);smhd.extend_from_slice(&[0;4]);child(&mut b,*b"smhd",smhd)?;}
 child(&mut b,*b"dinf",dinf()?)?;child(&mut b,*b"stbl",stbl(s,offset)?)?;Ok(b)
}
fn trak(s:&Selected<'_>,duration:u64,offset:u64)->Result<Vec<u8>>{
 let mut b=Vec::new();child(&mut b,*b"tkhd",tkhd(s,duration))?;child(&mut b,*b"edts",edts(s)?)?;
 let mut m=Vec::new();child(&mut m,*b"mdhd",mdhd(s))?;child(&mut m,*b"hdlr",hdlr(s.track.kind))?;child(&mut m,*b"minf",minf(s,offset)?)?;child(&mut b,*b"mdia",m)?;Ok(b)
}
fn moov(sel:&[Selected<'_>],scale:u32,duration:u64,mut offset:u64)->Result<Vec<u8>>{
 let next=sel.iter().map(|s|s.track.id).max().ok_or_else(||fail("MP4 no tracks"))?.checked_add(1).ok_or_else(||fail("MP4 next track id"))?;
 let mut b=Vec::new();child(&mut b,*b"mvhd",mvhd(scale,duration,next))?;
 for s in sel{child(&mut b,*b"trak",trak(s,duration,offset)?)?;offset=offset.checked_add(s.payload_len).ok_or_else(||fail("MP4 chunk offset overflow"))?;}
 atom(*b"moov",b)
}
fn io<T>(r:std::io::Result<T>)->Result<T>{r.map_err(|e|format!("MP4 output/input I/O: {e}"))}
/// Preflights all selected sample intervals and output box lengths before the
/// first write. Caller is responsible for a fresh staged, distinct output and
/// atomic publication; I/O failure may leave partial output on W.
pub fn write_clip<R:Read+Seek,W:Write>(input:&mut R,output:&mut W,movie:&Movie,plan:&ClipPlan)->Result<()>{
 let file_size=io(input.seek(SeekFrom::End(0)))?;
 let selected=select(movie,plan,file_size)?;
 let payload=selected.iter().try_fold(0u64,|n,s|n.checked_add(s.payload_len).ok_or_else(||fail("MP4 mdat overflow")))?;
 let ftyp=ftyp()?;let dummy=moov(&selected,plan.movie_timescale,plan.duration,0)?;
 let mdat_size=payload.checked_add(16).ok_or_else(||fail("MP4 mdat size overflow"))?;
 let offset=(ftyp.len() as u64).checked_add(dummy.len() as u64).and_then(|n|n.checked_add(16)).ok_or_else(||fail("MP4 output offset overflow"))?;
 offset.checked_add(payload).ok_or_else(||fail("MP4 output size overflow"))?;
 let moov=moov(&selected,plan.movie_timescale,plan.duration,offset)?;
 if moov.len()!=dummy.len(){return Err(fail("MP4 co64 metadata sizing mismatch"))}
 drop(dummy);
 io(output.write_all(&ftyp))?;io(output.write_all(&moov))?;
 let mut mdat=Vec::with_capacity(16);be32(&mut mdat,1);mdat.extend_from_slice(b"mdat");be64(&mut mdat,mdat_size);io(output.write_all(&mdat))?;
 let mut buf=[0u8;COPY_BYTES];
 for s in &selected{for p in s.samples{
  io(input.seek(SeekFrom::Start(p.offset)))?;let mut left=p.size as usize;
  while left!=0{let n=left.min(buf.len());io(input.read_exact(&mut buf[..n]))?;io(output.write_all(&buf[..n]))?;left-=n;}
 }}
 io(output.flush())
}
#[cfg(test)]
mod tests{
 use super::*;
 use std::io::Cursor;
 fn description(kind:Kind)->Vec<u8>{
  let mut out=full(0,0);be32(&mut out,1);let mut entry=vec![0; if kind==Kind::Video{78}else{28}];entry[7]=1;
  child(&mut out,if kind==Kind::Video{*b"avc1"}else{*b"mp4a"},entry).unwrap();atom(*b"stsd",out).unwrap()
 }
 fn fixture()->(Movie,ClipPlan){
  let t=Track{id:1,kind:Kind::Video,timescale:1000,width:16,height:16,stsd:description(Kind::Video),edits:vec![],samples:vec![Sample{offset:0,size:2,dts:0,duration:40,cts_offset:0,sync:true},Sample{offset:3,size:3,dts:40,duration:40,cts_offset:0,sync:true},Sample{offset:7,size:2,dts:80,duration:40,cts_offset:0,sync:false}]};
  (Movie{timescale:1000,duration:120,tracks:vec![t]},ClipPlan{movie_timescale:1000,actual_start:40,duration:80,tracks:vec![TrackPlan{track_index:0,first:1,end:3,media_time:0,empty_duration:0,segment_duration:80}]})
 }
 #[test]fn offset_exact_and_payload_stream_copy(){
  let (m,p)=fixture();let mut out=vec![];write_clip(&mut Cursor::new(b"0123456789"),&mut out,&m,&p).unwrap();
  let co=out.windows(4).position(|x|x==b"co64").unwrap();let at=u64::from_be_bytes(out[co+12..co+20].try_into().unwrap()) as usize;
  assert_eq!(&out[at..],b"34578");assert_eq!(&out[at-12..at-8],b"mdat");assert_eq!(out.len()-at,5);
  assert!(out.windows(m.tracks[0].stsd.len()).any(|x|x==m.tracks[0].stsd));
 }
 #[test]fn invalid_bounds_before_first_write(){
  let (mut m,p)=fixture();m.tracks[0].samples[2].offset=9;let mut out=vec![];
  assert!(write_clip(&mut Cursor::new(b"0123456789"),&mut out,&m,&p).is_err());assert!(out.is_empty());
 }
 #[test]fn signed_ctts_and_nonkey_rejection(){
  let (mut m,mut p)=fixture();m.tracks[0].samples[2].cts_offset=-20;p.duration=60;p.tracks[0].segment_duration=60;
  let mut out=vec![];write_clip(&mut Cursor::new(b"0123456789"),&mut out,&m,&p).unwrap();let c=out.windows(4).position(|x|x==b"ctts").unwrap();assert_eq!(out[c+4],1);
  m.tracks[0].samples[1].sync=false;let mut out=vec![];assert!(write_clip(&mut Cursor::new(b"0123456789"),&mut out,&m,&p).is_err());assert!(out.is_empty());
 }
}
