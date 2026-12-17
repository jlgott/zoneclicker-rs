//! Placeholder wiring. Step 2 replaces this with the overlay.

use std::path::Path;

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.len() == 3 && args[1] == "replay" {
        if let Err(message) = zoneclicker::replay::replay(Path::new(&args[2])) {
            eprintln!("{message}");
            std::process::exit(1);
        }
        return;
    }
    println!("overlay not built yet (step 2)");
}
