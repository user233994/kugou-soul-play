use soul_soxr::{Phase,Resampler};
fn run(input:&[f64],src:u32,dst:u32,phase:Phase,quality:u32,random:bool)->Vec<f64>{
 let mut r=Resampler::new(src,dst,2,quality,phase).unwrap();
 let mut result=Vec::new();let mut offset=0;let mut seed=19u32;
 while offset<input.len(){seed=seed.wrapping_mul(1664525).wrapping_add(1013904223);
  let frames=if random{1+(seed as usize%2048)}else{input.len()/2};
  let end=(offset+frames*2).min(input.len());result.extend(r.process(&input[offset..end]).unwrap());offset=end;
 }
 result.extend(r.finish().unwrap());assert!(r.finish().unwrap().is_empty());result
}
#[test]
fn whole_input_and_random_stream_chunks_are_equivalent(){
 for (src,dst) in [(44100,96000),(96000,44100),(192000,48000),(48000,48000)]{
  let input:Vec<_>=(0..16384).flat_map(|i|{let v=(i as f64*0.071).sin()*0.5+if i==4000{0.2}else{0.0};[v,(i as f64*0.037).cos()*0.3]}).collect();
  for phase in [Phase::Linear,Phase::Intermediate,Phase::Minimum]{for quality in 0..4{
   let a=run(&input,src,dst,phase,quality,false);let b=run(&input,src,dst,phase,quality,true);
   assert_eq!(a.len(),b.len());let max=a.iter().zip(&b).map(|(x,y)|(x-y).abs()).fold(0f64,f64::max);
   let different16=a.iter().zip(&b).filter(|(x,y)|(**x*32767.0).round()!=(**y*32767.0).round()).count();
   assert!(max<1e-10,"{src}->{dst} {phase:?} quality={quality}: {max}");
   println!("soxr {src}->{dst} {phase:?} q={quality}: samples={} max_abs={max:e} different_i16={different16}",a.len());
  }}
 }
}
