use crate::dcs::trunk_wizard::monitor;

mod ai;
mod dcs;

fn main() -> std::io::Result<()> {
    monitor()?;
    Ok(())
}
