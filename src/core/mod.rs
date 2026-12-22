pub mod constants;
pub mod resources;
pub mod states;

pub use constants::*;
pub use resources::*;
pub use states::*;

/// Automatic rendering benchmark is opt-in and only available in profiling builds.
pub fn benchmark_active() -> bool {
    #[cfg(feature = "benchmark")]
    {
        static ACTIVE: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
        *ACTIVE.get_or_init(|| std::env::var("BEVY_BENCHMARK").is_ok_and(|v| v == "1"))
    }
    #[cfg(not(feature = "benchmark"))]
    { false }
}
