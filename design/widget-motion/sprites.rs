#[path="../../hands/src/lib.rs"] mod hands;
use std::io::Write;
fn main(){
 let android=std::env::args().nth(1).as_deref()==Some("android");
 let mut file=std::fs::File::create(if android {"target/pocket.rgba"} else {"target/widget.rgba"}).unwrap();
 for (i,t) in hands::greeting::frames().enumerate(){
 if android && !(15..=37).contains(&i){continue}
 let mut frame=hands::greeting::draw_at(t,if android {736} else {hands::SIZE});
 for p in frame.chunks_exact_mut(4){
 let a=p[3] as u32;
 if a>0{ for v in &mut p[0..3]{ *v=((*v as u32*255+a/2)/a).min(255) as u8; }}
 }
 file.write_all(&frame).unwrap()
 }
}
