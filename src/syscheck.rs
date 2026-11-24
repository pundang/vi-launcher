//! What the host must have for an Xbox Series title: the console's Zen 2
//! CPU extensions (titles fault with an illegal instruction without them;
//! the list XCL's launcher checks).

pub const REQUIRED: &[&str] = &[
    "SSE4.2", "POPCNT", "AVX", "AVX2", "FMA", "F16C", "BMI1", "BMI2", "LZCNT", "MOVBE",
];

/// The required extensions this CPU lacks; `None` when not an x86-64 host.
pub fn missing_cpu_features() -> Option<Vec<&'static str>> {
    #[cfg(target_arch = "x86_64")]
    {
        let has = |n: &str| match n {
            "SSE4.2" => std::arch::is_x86_feature_detected!("sse4.2"),
            "POPCNT" => std::arch::is_x86_feature_detected!("popcnt"),
            "AVX" => std::arch::is_x86_feature_detected!("avx"),
            "AVX2" => std::arch::is_x86_feature_detected!("avx2"),
            "FMA" => std::arch::is_x86_feature_detected!("fma"),
            "F16C" => std::arch::is_x86_feature_detected!("f16c"),
            "BMI1" => std::arch::is_x86_feature_detected!("bmi1"),
            "BMI2" => std::arch::is_x86_feature_detected!("bmi2"),
            "LZCNT" => std::arch::is_x86_feature_detected!("lzcnt"),
            "MOVBE" => std::arch::is_x86_feature_detected!("movbe"),
            _ => false,
        };
        Some(REQUIRED.iter().copied().filter(|n| !has(n)).collect())
    }
    #[cfg(not(target_arch = "x86_64"))]
    None
}
