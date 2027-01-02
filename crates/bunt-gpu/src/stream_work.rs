//! Startup controls for the streaming experiments.
macro_rules! feature {
    ($name:ident, $key:literal) => {
        pub(crate) fn $name() -> bool {
            static ENABLED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
            *ENABLED.get_or_init(|| bunt_core::config::stream_option($key))
        }
    };
}

feature!(descriptor_ranges, "BUNT_DESCRIPTOR_RANGES");
feature!(barrier_batches, "BUNT_BARRIER_BATCHES");
feature!(reclaim, "BUNT_RECLAIM_TEXTURES");
feature!(copy_waits, "BUNT_COPY_FIRST_USE");
feature!(budget, "BUNT_UPLOAD_BUDGET");
feature!(frame_gate, "BUNT_FRAME_GATE");
feature!(overlay, "BUNT_OVERLAP_OVERLAY");
feature!(split, "BUNT_SPLIT_PRESENT");
feature!(wc, "BUNT_WC_AVX2");

pub(crate) fn split_present() -> bool {
    crate::frame_lab::policy("present", split())
}

#[test]
fn split_present_follows_streaming_defaults_and_explicit_overrides() {
    const CHILD: &str = "BUNT_TEST_SPLIT_DEFAULT";
    if let Ok(expected) = std::env::var(CHILD) {
        assert_eq!(split_present(), expected == "1");
        return;
    }
    for (group, local, expected) in [
        (None, None, "1"),
        (Some("0"), None, "0"),
        (None, Some("0"), "0"),
        (Some("0"), Some("1"), "1"),
    ] {
        let mut cmd = std::process::Command::new(std::env::current_exe().unwrap());
        cmd.arg("split_present_follows_streaming_defaults_and_explicit_overrides")
            .env(CHILD, expected)
            .env_remove("BUNT_ROTATE")
            .env_remove("BUNT_STREAM_WORK")
            .env_remove("BUNT_SPLIT_PRESENT");
        if let Some(value) = group {
            cmd.env("BUNT_STREAM_WORK", value);
        }
        if let Some(value) = local {
            cmd.env("BUNT_SPLIT_PRESENT", value);
        }
        let output = cmd.output().unwrap();
        assert!(
            output.status.success() && String::from_utf8_lossy(&output.stdout).contains("1 passed")
        );
    }
}
