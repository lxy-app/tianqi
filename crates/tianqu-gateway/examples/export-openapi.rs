use std::error::Error;

use tianqu_gateway::openapi::document;

fn main() -> Result<(), Box<dyn Error>> {
    println!("{}", document().to_pretty_json()?);
    Ok(())
}
