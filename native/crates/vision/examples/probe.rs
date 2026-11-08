//! Probe the models: `cargo run -p vision --example probe -- <models dir>`.
use vision::tflite;
fn main() {
    let dir = std::env::args().nth(1).expect("models dir");
    let task = std::fs::read(format!("{dir}/face_landmarker.task")).unwrap();
    match effectcraft_segment::mediapipe::FaceLandmarker::from_task(&task) {
        Ok(_) => println!("face landmarker: loads"),
        Err(e) => println!("face landmarker: {e}"),
    }
    let seg = std::fs::read(format!("{dir}/selfie_multiclass_256x256.tflite")).unwrap();
    println!("segmenter ops: {:?}", vision::tflite::op_codes(&seg));
    match tflite::Model::read(&seg) {
        Ok(m) => {
            println!("segmenter reads: input {:?}, output {:?}", m.input_shape(0), m.output(0));
            let n: usize = m.input_shape(0).unwrap().iter().product();
            let t = std::time::Instant::now();
            match m.run(&[&vec![0.5f32; n]]) {
                Ok(o) => println!("segmenter runs: {} outputs, {} values, {:?}", o.len(), o[0].len(), t.elapsed()),
                Err(e) => println!("segmenter run: {e}"),
            }
        }
        Err(e) => println!("segmenter read: {e}"),
    }
}