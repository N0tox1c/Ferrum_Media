use std::io::{self,Read,Write};
fn main(){
 let mut input=Vec::new();io::stdin().read_to_end(&mut input).unwrap();
 let mut args=std::env::args().skip(1);let mode=args.next().unwrap();
 let r=if mode=="enc"{fm_r03_draft::zlib::encode(&input)}else{fm_r03_draft::zlib::inflate(&input,args.next().unwrap().parse().unwrap())};
 match r{Ok(data)=>io::stdout().write_all(&data).unwrap(),Err(e)=>{eprintln!("{e}");std::process::exit(1)}}
}
