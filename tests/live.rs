//! Live tests against api.ercot.com. Ignored by default.
//!
//! Run with `ERCOT_USERNAME`, `ERCOT_PASSWORD` and `ERCOT_SUBSCRIPTION_KEY` set:
//! `cargo test --test live -- --ignored --nocapture --test-threads=1`
//!
//! NEVER run these in public CI: they use your own ERCOT credentials, which must not be shared, and ERCOT caps downloads of the same report at 3 per 12 months. Use your own credentials on your own machine.

#[path = "live/checks.rs"]
mod checks;

#[path = "support/wiremock.rs"]
mod wiremock;

use ercot::{Client, Credentials};

/// Read a live credential from the named environment variable.
fn key(name: &str) -> Option<String> {
    std::env::var(name).ok()
}

fn client() -> Client {
    Client::new(Credentials::from_lookup(key).expect("ERCOT_* credentials")).expect("client")
}

macro_rules! live {
    ($($name:ident),* $(,)?) => {$(
        #[test]
        #[ignore = "needs ERCOT credentials and network"]
        fn $name() {
            wiremock::block_on(async {
                match checks::$name(&client()).await {
                    Ok(summary) => println!("{}: {summary}", stringify!($name)),
                    Err(failure) => panic!("{}: {failure}", stringify!($name)),
                }
            });
        }
    )*};
}

live!(
    catalog,
    product,
    rt_spp,
    dam_spp,
    rt_lmp,
    actual_load,
    load_forecast,
    wind_5min,
    solar_5min,
    system_generation,
    fuel_mix,
    archive,
    generic_query_all,
    unknown_param,
);
