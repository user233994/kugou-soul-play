use soul_r8brain::{Phase,PrecisionProfile,Resampler};
fn run(input:&[f64],src:f64,dst:f64,phase:Phase,random:bool)->Vec<f64>{
 let maxlen=input.len();let mut r=Resampler::with_phase(src,dst,maxlen,2.0,PrecisionProfile::Bits24,phase);
 let mut buffer=vec![0.0;r.max_output_len()];let mut result=Vec::new();let mut offset=0;let mut seed=19u32;
 while offset<input.len(){seed=seed.wrapping_mul(1664525).wrapping_add(1013904223);
  let count=if random{1+(seed as usize%2048)}else{maxlen};let end=(offset+count).min(input.len());
  let n=r.process(&input[offset..end],&mut buffer);result.extend_from_slice(&buffer[..n]);offset=end;
 }
 let expected=(input.len() as f64*dst/src).round() as usize;let zeros=vec![0.;maxlen];
 for _ in 0..32{if result.len()>=expected{break;}let n=r.process(&zeros,&mut buffer);result.extend_from_slice(&buffer[..n]);}
 assert!(result.len()>=expected);result.truncate(expected);result
}
#[test]
fn whole_input_and_random_stream_chunks_are_equivalent(){
 let input:Vec<_>=(0..16384).map(|i|(i as f64*0.071).sin()*0.5+if i==4000{0.2}else{0.0}).collect();
 for (src,dst) in [(44100.,96000.),(96000.,44100.),(192000.,48000.),(48000.,48000.)]{
  for phase in [Phase::Linear,Phase::Minimum]{
   let a=run(&input,src,dst,phase,false);let b=run(&input,src,dst,phase,true);assert_eq!(a.len(),b.len());
   let max=a.iter().zip(&b).map(|(x,y)|(x-y).abs()).fold(0f64,f64::max);
   let different16=a.iter().zip(&b).filter(|(x,y)|(**x*32767.0).round()!=(**y*32767.0).round()).count();
   assert!(max<1e-9,"{src}->{dst} {phase:?}: {max}");
   println!("r8brain {src}->{dst} {phase:?}: samples={} max_abs={max:e} different_i16={different16}",a.len());
  }
 }
}
