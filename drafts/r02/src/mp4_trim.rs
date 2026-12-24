//! Constrained MP4 edit-list trim plan. Media is copied in decode order from a
//! preceding closed random-access sample through the end of the last required
//! GOP. Requested movie presentation start/end are retained via unit-rate
//! edit mapping; copied preroll/postroll do not extend the presentation edit.
//! No floating point, timestamp synthesis, media transcode, or arbitrary
//! non-unit edit lists. Audio gets one preceding sample when present.
//! Leading empty edits may precede the requested interval but may not
//! overlap it: observed AAC players can expose a partial trailing packet.
use super::{ClipPlan,Kind,Movie,Result,Sample,Track,TrackPlan};

const MAX_SAMPLES:usize=4_000_000;
fn exact_scale(v:u64,num:u32,den:u32)->Result<u64>{
    if num==0||den==0{return Err("zero MP4 timescale".into())}
    let n=u128::from(v)*u128::from(num);
    let den=u128::from(den);
    if n%den!=0{return Err("MP4 trim time not exactly representable in destination timescale".into())}
    u64::try_from(n/den).map_err(|_|"MP4 trim time overflow".into())
}
fn pts(s:&Sample)->i128{i128::from(s.dts)+i128::from(s.cts_offset)}
fn presentation_end(s:&Sample)->i128{pts(s)+i128::from(s.duration)}
struct Mapping{start:i128,end:i128,empty:u64,duration:u64}
fn map(movie:&Movie,t:&Track,start:u64,end:u64)->Result<Mapping>{
    // At most a single optional leading empty edit and a single nonnegative
    // media edit. Parser has already rejected non-unit playback rates.
    let (leading,media,segment)=match t.edits.as_slice(){
        []=>(0,0,movie.duration),
        [e] if e.media_time>=0 && e.segment_duration>0=>(0,e.media_time,e.segment_duration),
        [empty,e] if empty.media_time==-1 && empty.segment_duration>0 && e.media_time>=0 && e.segment_duration>0=>
            (empty.segment_duration,e.media_time,e.segment_duration),
        _=>return Err("MP4 trim supports only one unit-rate media edit with optional leading empty edit".into())
    };
    let edit_end=leading.checked_add(segment).ok_or("MP4 input edit duration overflow")?;
    if end>edit_end{return Err("requested clip extends beyond a track media edit".into())}
    if start<leading{return Err("MP4 clip overlaps leading empty edit (exact visible playback duration unsupported)".into())}
    let active=start.max(leading);
    if active>=end{return Err("requested clip includes no media for a track".into())}
    let media_start=i128::from(media)+i128::from(exact_scale(active-leading,t.timescale,movie.timescale)?);
    let media_end=i128::from(media)+i128::from(exact_scale(end-leading,t.timescale,movie.timescale)?);
    if media_end<=media_start{return Err("MP4 empty mapped media interval".into())}
    Ok(Mapping{start:media_start,end:media_end,empty:active-start,duration:end-active})
}
fn validate_decode_clock(t:&Track)->Result<()>{
    if t.timescale==0||t.samples.is_empty()||t.samples.len()>MAX_SAMPLES{return Err("unsupported MP4 track sample extent/timescale".into())}
    let mut next=t.samples[0].dts;
    for s in &t.samples{
        if s.size==0||s.duration==0||s.dts!=next{return Err("MP4 trim requires nonempty samples and contiguous DTS".into())}
        next=s.dts.checked_add(u64::from(s.duration)).ok_or("MP4 DTS overflow")?;
        // Checked output edit media_time is signed; reject unrepresentable
        // source presentation times before selecting any candidate interval.
        if pts(s)<i128::from(i64::MIN)||presentation_end(s)>i128::from(i64::MAX){return Err("MP4 presentation time outside signed timeline".into())}
        if t.kind==Kind::Audio && s.cts_offset!=0{return Err("MP4 audio composition offsets unsupported".into())}
    }
    Ok(())
}
/// Coverage is established in presentation order, not decode order. Overlap
/// and gaps are rejected rather than filled or silently discarded.
fn require_coverage(samples:&[Sample],start:i128,end:i128)->Result<()>{
    let mut ranges:Vec<(i128,i128)>=samples.iter().filter_map(|s|{
        let p=pts(s);let q=presentation_end(s);(p<end&&q>start).then_some((p,q))
    }).collect();
    ranges.sort_unstable();
    let mut cursor=start;
    for (p,q) in ranges{
        if q<=cursor||p.max(start)!=cursor{return Err("MP4 presentation gap/overlap in requested interval".into())}
        cursor=q.min(end);
    }
    if cursor!=end{return Err("requested clip exceeds available track presentation".into())}
    Ok(())
}
fn video_interval(t:&Track,m:&Mapping)->Result<(usize,usize)>{
    // Sync is a parser-proven AVC IDR/closed random access flag. Reject even
    // nominally sync-aligned cuts if the surrounding presentation spans
    // cross GOP boundaries (leading/open GOP not supported here).
    let sync:Vec<usize>=t.samples.iter().enumerate().filter_map(|(i,s)|s.sync.then_some(i)).collect();
    if sync.first()!=Some(&0){return Err("MP4 video begins without a proven sync sample".into())}
    for (g,&i) in sync.iter().enumerate(){
        let next=sync.get(g+1).copied().unwrap_or(t.samples.len());
        let start=pts(&t.samples[i]);
        let boundary=t.samples.get(next).map(pts);
        if boundary.is_some_and(|p|p<=start){return Err("MP4 sync presentation timestamps not increasing".into())}
        for s in &t.samples[i..next]{
            if pts(s)<start||boundary.is_some_and(|p|presentation_end(s)>p){
                return Err("MP4 GOP presentation crosses random-access boundary".into())
            }
        }
    }
    let first=sync.iter().copied().take_while(|i|pts(&t.samples[*i])<=m.start).last().ok_or("no preceding proven random-access sample")?;
    // Copy complete last required GOP. The next sync's picture itself is not
    // required because the preceding decode interval ends before that GOP.
    let end=sync.iter().copied().find(|i|*i>first&&pts(&t.samples[*i])>=m.end).unwrap_or(t.samples.len());
    require_coverage(&t.samples[first..end],m.start,m.end)?;
    Ok((first,end))
}
fn audio_interval(t:&Track,m:&Mapping)->Result<(usize,usize)>{
    let visible_first=t.samples.iter().position(|s|pts(s)<=m.start&&presentation_end(s)>m.start).ok_or("requested clip has no initial audio coverage")?;
    let visible_end=t.samples.iter().rposition(|s|pts(s)<m.end).ok_or("requested clip has no final audio coverage")?+1;
    if visible_end<=visible_first{return Err("empty MP4 audio interval".into())}
    // An AAC overlap window can depend on the preceding access unit. Copy
    // one available hidden preroll unit, retaining the requested media edit.
    let first=visible_first.saturating_sub(1);
    require_coverage(&t.samples[first..visible_end],m.start,m.end)?;
    Ok((first,visible_end))
}
pub fn plan(movie:&Movie,start_ms:u64,duration_ms:u64)->Result<ClipPlan>{
    if movie.timescale==0||duration_ms==0||movie.duration==0{return Err("invalid MP4 movie timescale/duration".into())}
    let start=exact_scale(start_ms,movie.timescale,1000)?;
    let duration=exact_scale(duration_ms,movie.timescale,1000)?;
    let end=start.checked_add(duration).ok_or("MP4 requested interval overflow")?;
    if duration==0||end>movie.duration{return Err("requested clip extends beyond movie presentation duration".into())}
    if movie.tracks.iter().filter(|t|t.kind==Kind::Video).count()!=1||
        movie.tracks.iter().filter(|t|t.kind==Kind::Audio).count()>1{
        return Err("MP4 trim currently requires exactly one video and at most one audio track".into())
    }
    let mut tracks=Vec::with_capacity(movie.tracks.len());
    for (track_index,t) in movie.tracks.iter().enumerate(){
        validate_decode_clock(t)?;
        let m=map(movie,t,start,end)?;
        let (first,last)=match t.kind{Kind::Video=>video_interval(t,&m)?,Kind::Audio=>audio_interval(t,&m)?};
        let media_time=i64::try_from(m.start-i128::from(t.samples[first].dts)).map_err(|_|"MP4 rebased edit media_time overflow")?;
        // A negative edit media_time would be ambiguous with the empty-edit
        // sentinel (-1), and poorly interoperable. Preserve or reject.
        if media_time<0{return Err("MP4 negative rebased edit media_time unsupported".into())}
        if m.empty.checked_add(m.duration)!=Some(duration){return Err("MP4 inconsistent presentation edit extent".into())}
        tracks.push(TrackPlan{track_index,first,end:last,media_time,empty_duration:m.empty,segment_duration:m.duration});
    }
    Ok(ClipPlan{movie_timescale:movie.timescale,actual_start:start,duration,tracks})
}

#[cfg(test)]
mod tests{
    use super::*;
    use crate::mp4::Edit;
    fn sample(dts:u64,duration:u32,cts_offset:i64,sync:bool)->Sample{
        Sample{offset:dts,size:1,dts,duration,cts_offset,sync}
    }
    fn track(kind:Kind,timescale:u32,samples:Vec<Sample>,edits:Vec<Edit>)->Track{
        Track{id:if kind==Kind::Video{1}else{2},kind,timescale,width:0,height:0,stsd:vec![],samples,edits}
    }
    #[test]fn reordered_closed_gops_copy_decode_preroll_and_postroll(){
        // Display order [0,2,1] and [3,5,4], decode order contiguous.
        // Positive composition offsets emulate the commonly authored AVC
        // initial edit which removes an initial composition lead.
        let video=track(Kind::Video,1000,vec![
            sample(0,100,100,true),sample(100,100,200,false),sample(200,100,0,false),
            sample(300,100,100,true),sample(400,100,200,false),sample(500,100,0,false),
            sample(600,100,100,true),sample(700,100,200,false),sample(800,100,0,false),
        ],vec![Edit{segment_duration:900,media_time:100}]);
        let audio=track(Kind::Audio,48000,(0..13).map(|i|sample(i*4800,4800,0,true)).collect(),vec![Edit{segment_duration:1100,media_time:4800}]);
        let movie=Movie{timescale:1000,duration:900,tracks:vec![video,audio]};
        let p=plan(&movie,350,400).unwrap();assert_eq!((p.actual_start,p.duration),(350,400));
        let v=&p.tracks[0];assert_eq!((v.first,v.end,v.media_time,v.segment_duration),(3,9,150,400));
        let a=&p.tracks[1];assert_eq!((a.first,a.end,a.media_time,a.segment_duration),(3,9,7200,400));
    }
    #[test]fn preceding_empty_edit_and_nonzero_input_edit_preserve_mapping(){
        let v=track(Kind::Video,1000,(0..20).map(|i|sample(i*100,100,0,i%5==0)).collect(),vec![]);
        let a=track(Kind::Audio,48000,(0..20).map(|i|sample(i*4800,4800,0,true)).collect(),vec![Edit{segment_duration:200,media_time:-1},Edit{segment_duration:1800,media_time:4800}]);
        let m=Movie{timescale:1000,duration:2000,tracks:vec![v,a]};
        let p=plan(&m,250,500).unwrap();assert_eq!((p.tracks[1].empty_duration,p.tracks[1].segment_duration,p.tracks[1].first,p.tracks[1].media_time),(0,500,0,7200));
        assert!(plan(&m,100,500).is_err());assert!(plan(&m,0,100).is_err());
    }
    #[test]fn exact_rescaling_and_reject_open_gop_duration_gaps(){
        let v=track(Kind::Video,3,vec![sample(0,1,0,true),sample(1,1,0,false),sample(2,1,0,false)],vec![]);
        let m=Movie{timescale:1000,duration:1000,tracks:vec![v]};
        assert!(plan(&m,100,200).is_err());assert!(plan(&m,0,1000).is_ok());
        let v=track(Kind::Video,1000,vec![sample(0,100,0,true),sample(100,100,200,false),sample(200,100,0,true),sample(300,100,-200,false)],vec![]);
        let m=Movie{timescale:1000,duration:400,tracks:vec![v]};
        assert!(plan(&m,0,400).is_err());
        let v=track(Kind::Video,1000,vec![sample(0,100,0,true),sample(100,100,100,false)],vec![]);
        let m=Movie{timescale:1000,duration:300,tracks:vec![v]};
        assert!(plan(&m,0,300).is_err());assert!(plan(&m,250,100).is_err());
    }
}
