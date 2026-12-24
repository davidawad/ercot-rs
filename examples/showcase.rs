//! Generation by fuel, decoded from an invented dashboard response. Offline:
//! `cargo run --example showcase`.

use ercot::FuelMix;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mix = FuelMix::from_json(include_bytes!("../tests/fixtures/fuel_mix.json"))?;
    let latest = mix.latest().ok_or("the sample has no snapshots")?;
    println!("ERCOT generation by fuel, {}", latest.at);
    println!("{:<18} {:>10} {:>12}", "fuel", "MW", "capacity MW");
    for (fuel, capacity) in &mix.monthly_capacity_mw {
        let mw = latest.generation_mw.get(fuel).copied().unwrap_or_default();
        println!("{fuel:<18} {mw:>10.0} {capacity:>12.0}");
    }
    println!("{:<18} {:>10.0}", "net total", latest.net_total_mw());
    Ok(())
}
