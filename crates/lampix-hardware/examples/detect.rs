//! Prints what LampixIA detects on this machine: `cargo run -p lampix-hardware --example detect`.

fn main() {
    let hw = lampix_hardware::Hardware::detect();
    println!("{hw:#?}");
    println!("main GPU: {:?}", hw.main_gpu().map(|g| &g.name));
    println!("usable GPU memory: {:.1} GiB", hw.usable_gpu_memory() as f64 / (1u64 << 30) as f64);
    println!("usable RAM: {:.1} GiB", hw.usable_ram() as f64 / (1u64 << 30) as f64);
}
