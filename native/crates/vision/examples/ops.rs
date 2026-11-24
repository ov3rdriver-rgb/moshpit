//! A TFLite model's operators (builtin codes) and whether this interpreter loads it, with its input and output
//! shapes. `cargo run --release -p vision --example ops -- <model.tflite>…`

fn main() {
    for path in std::env::args().skip(1) {
        let bytes = std::fs::read(&path).unwrap();
        let mut codes = vision::tflite::op_codes(&bytes).unwrap_or_default();
        codes.sort();
        codes.dedup();
        println!("{path}\n  operators: {codes:?}");
        match vision::tflite::Model::read(&bytes) {
            Ok(m) => {
                println!("  loads; input {:?}", m.input_shape(0));
                for k in 0..8 {
                    if let Some((shape, name)) = m.output(k) {
                        println!("  output {k}: {shape:?} {name}");
                    }
                }
            }
            Err(e) => println!("  doesn't load: {e}"),
        }
    }
}
