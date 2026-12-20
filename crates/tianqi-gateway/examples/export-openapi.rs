use std::error::Error;

use tianqi_gateway::openapi::document;

fn main() -> Result<(), Box<dyn Error>> {
    println!("{}", document().to_pretty_json()?);
    Ok(())
}
