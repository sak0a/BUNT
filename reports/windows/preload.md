# Masked pipeline experiment under review

This is a read-only record of the tested change to BUNT main at `703aff4925589195a9a1145e29b9709be2002028`. The branch carrying this report changes no engine files. Keep this experiment off pending further checks.

## Where to challenge the implementation

- `take_exact_quad` checks a flag for low system commit. With drawn pipeline retention disabled the first measurement of headroom can occur after several variants are already queued. Test low headroom at startup and after queue admission, including a draw that races the worker. Check for an unnecessary build and a permanent refusal separately. No out-of-memory failure was observed.
- Check empty and skipped shaders, a live shader resolved under a different stage, a base that was already warmed and released, zero resident capacity, disabled resident preload and offline compilation. The original queue unit test does not run the entire startup path.
- Require a fresh timing comparison after any change. An earlier diagnostic finding for first-use waits cannot certify a revised implementation.

## Original diff for inspection

Original SHA-256 `989ed079f41bfdfe728f478887cfd09e56eb61dc743a929068e30163057b737c`. The only presentation change in the fenced text is that blank context lines omit the single space that Git normally emits. To check the original digest substitute a single ASCII space for each completely empty line inside the fence, keeping LF line endings and the final LF.

````diff
diff --git a/crates/jaxe-gpu/src/pipeline/make.rs b/crates/jaxe-gpu/src/pipeline/make.rs
index e40d33d..83c1e85 100644
--- a/crates/jaxe-gpu/src/pipeline/make.rs
+++ b/crates/jaxe-gpu/src/pipeline/make.rs
@@ -1574,8 +1574,8 @@ pub(crate) fn created(p: Pending) -> Arc<Pending> {
 /// second batch included, which the title itself creates only when its
 /// world loads.
 ///
-/// With each listed pipeline the quad mask variant ([`Pending::quad_of`])
-/// if it draws to a target set a variant was drawn with. The title sets a
+/// Quad variants normally wait for the first masked draw. Preloading can
+/// target exact variants or whole target sets. The title sets a
 /// quad sample mask for the fading draws of its G-buffer draw lists, LOD
 /// cross-fades and entity alpha, and one title pipeline serves its masked
 /// and unmasked draws:
@@ -1602,32 +1602,66 @@ fn preload() -> bool {
     })
 }

-/// Whether the quad mask variants of the listed pipelines are made ahead of
-/// time ([`listed`]).
-///
-/// The host driver compiles a quad mask variant as its own pipeline (its own
-/// pixel program), so making all of them ahead of time is a compile of every
-/// one of them, and a run may never draw most of them (11,217 of the 88,546
-/// on a card whose driver takes seconds a pipeline). The reference leaves
-/// them out too: its quad prewarm is off by default, and a draw that
-/// asks for a variant waits for it then.
-///
-/// `JAXE_QUAD_PREWARM=1` makes them all ahead of time as before.
-fn quad_prewarm() -> bool {
-    static ON: OnceLock<bool> = OnceLock::new();
-    *ON.get_or_init(|| {
-        let on = std::env::var("JAXE_QUAD_PREWARM").is_ok_and(|v| {
-            matches!(v.trim().to_ascii_lowercase().as_str(), "1" | "on" | "true" | "yes")
-        });
-        if on {
-            tracing::info!(
-                "pipelines (JAXE_QUAD_PREWARM): the quad mask variants of every listed pipeline are made ahead of time"
-            );
+/// A quad mask needs its own host pipeline. Expanding one previous draw
+/// to every pipeline with the same targets can queue thousands of variants.
+#[derive(Clone, Copy, Debug, Eq, PartialEq)]
+enum QuadPrewarm {
+    Off,
+    Targets,
+    Exact,
+}
+
+impl QuadPrewarm {
+    fn parse(value: Option<&str>) -> Self {
+        match value
+            .unwrap_or_default()
+            .trim()
+            .to_ascii_lowercase()
+            .as_str()
+        {
+            "1" | "on" | "true" | "yes" => Self::Targets,
+            "exact" => Self::Exact,
+            _ => Self::Off,
         }
-        on
+    }
+
+    /// The history names bases, but the resident prefix names variants.
+    /// No prefix means no exact preloads, including offline precompilation.
+    fn exact_bases(
+        self,
+        hot: &HashSet<String>,
+        history: impl FnOnce() -> HashSet<String>,
+    ) -> HashSet<String> {
+        if self != Self::Exact || hot.is_empty() {
+            return HashSet::new();
+        }
+        let mut bases = history();
+        bases.retain(|key| hot.contains(&quad_key(key)));
+        bases
+    }
+}
+
+fn quad_prewarm() -> QuadPrewarm {
+    static MODE: OnceLock<QuadPrewarm> = OnceLock::new();
+    *MODE.get_or_init(|| {
+        let mode = QuadPrewarm::parse(std::env::var("JAXE_QUAD_PREWARM").ok().as_deref());
+        if mode != QuadPrewarm::Off {
+            tracing::info!(?mode, "pipelines: quad mask preload (JAXE_QUAD_PREWARM)");
+        }
+        mode
     })
 }

+/// Use the resolved key. A live shader can have a different stage from the
+/// listed one. Two records can also resolve to the same host pipeline.
+fn take_exact_quad(p: &Pending, bases: &mut HashSet<String>) -> bool {
+    !bases.is_empty()
+        && p.graphics.is_some()
+        && !p.computes()
+        && !DRAWN_COMMIT_LOW.load(Ordering::Relaxed)
+        && bases.remove(p.key())
+}
+
 fn listed() {
     HOLD.store(true, Ordering::Relaxed);
     let spawned = std::thread::Builder::new()
@@ -1660,7 +1694,9 @@ fn listed() {
                     "pipelines: previously used pipelines prioritized"
                 );
             }
-            let target_sets: HashSet<String> = if quad_prewarm() {
+            let mode = quad_prewarm();
+            let mut exact = mode.exact_bases(&hot_keys, super::created::quads);
+            let target_sets: HashSet<String> = if mode == QuadPrewarm::Targets {
                 let with_variant = super::created::quads();
                 list.iter()
                     .filter(|p| with_variant.contains(&p.key))
@@ -1724,15 +1760,9 @@ fn listed() {
                 {
                     candidates.push(p.clone());
                 }
-                // The quad mask variant of a listed pipeline is not made ahead of
-                // time unless it is asked for ([`quad_prewarm`]): the host driver
-                // compiles each variant as its own pipeline (its own pixel
-                // program), so making all of them ahead of time is a compile of
-                // every one of them that a run may never draw. The reference
-                // leaves them out too (its quad prewarm is off by
-                // default), and a draw that asks for one waits for it then
-                // ([`ready`]), with the frame's budget when it is asked for.
-                if variant {
+                // A base may already have warmed and been released. Its
+                // variant can still be new work for the same queue.
+                if variant || take_exact_quad(&p, &mut exact) {
                     let q = shared(Pending::quad_of(&p));
                     if hot_keys.contains(q.key()) {
                         q.preload_resident.store(true, Ordering::Relaxed);
@@ -3617,6 +3647,113 @@ mod tests {
         assert!(warms_driver_for(ColdDriver::All, false, true, || false));
     }

+    #[test]
+    fn quad_prewarm_preserves_target_set_aliases_and_defaults_to_first_use() {
+        for value in [None, Some(""), Some("0"), Some("off"), Some("unknown")] {
+            assert_eq!(QuadPrewarm::parse(value), QuadPrewarm::Off);
+        }
+        for value in ["1", "on", " True ", "YES"] {
+            assert_eq!(QuadPrewarm::parse(Some(value)), QuadPrewarm::Targets);
+        }
+        assert_eq!(QuadPrewarm::parse(Some(" Exact ")), QuadPrewarm::Exact);
+        let no_read = || panic!("unexpected history read");
+        let hot = HashSet::from(["unused".to_owned()]);
+        for mode in [QuadPrewarm::Off, QuadPrewarm::Targets] {
+            assert!(mode.exact_bases(&hot, no_read).is_empty());
+        }
+        assert!(
+            QuadPrewarm::Exact
+                .exact_bases(&HashSet::new(), no_read)
+                .is_empty()
+        );
+    }
+
+    #[test]
+    fn exact_quad_requires_both_keys_and_queues_the_draw_variant_once() {
+        use super::super::created;
+        // The pipeline cache, switches and shared pipeline map are process-wide.
+        const CHILD: &str = "JAXE_TEST_EXACT_QUAD";
+        if std::env::var_os(CHILD).is_none() {
+            let out = std::process::Command::new(std::env::current_exe().unwrap())
+                .args([
+                    "--exact",
+                    "pipeline::make::tests::exact_quad_requires_both_keys_and_queues_the_draw_variant_once",
+                ])
+                .env(CHILD, "1")
+                .env("JAXE_QUAD_PREWARM", "exact")
+                .env("JAXE_PRELOAD_HOT_MAX", "1")
+                .output()
+                .unwrap();
+            let log = String::from_utf8_lossy(&out.stdout);
+            assert!(
+                out.status.success() && log.contains("1 passed"),
+                "{log}{}",
+                String::from_utf8_lossy(&out.stderr)
+            );
+            return;
+        }
+        let dir = std::env::temp_dir().join(format!("jaxe-quad-{}", std::process::id()));
+        std::fs::create_dir(&dir).unwrap();
+        super::super::use_pipeline_cache(dir.clone());
+        let make = |bytes: &[u8]| {
+            shared(Pending::new(
+                vec![super::super::shader("mesh", bytes)],
+                Some(Box::default()),
+            ))
+        };
+        let a = make(b"exact quad A");
+        let b = make(b"exact quad B");
+        assert_eq!(
+            a.graphics.as_ref().unwrap().target_set(),
+            b.graphics.as_ref().unwrap().target_set()
+        );
+        // The two draws saw the same targets, but only A fits the hot prefix.
+        for base in [&a, &b] {
+            created::note_quad(base.key());
+            created::note_hot(&quad_key(base.key()));
+        }
+        created::save().unwrap().unwrap();
+        let hot = created::hots_ordered()
+            .into_iter()
+            .take(hot_max())
+            .collect();
+        let mut bases = quad_prewarm().exact_bases(&hot, created::quads);
+        std::fs::remove_dir_all(&dir).unwrap();
+        assert_eq!(hot.len(), 1);
+        assert!(quad_prewarm().exact_bases(&hot, HashSet::new).is_empty());
+        assert!(!take_exact_quad(&b, &mut bases));
+        DRAWN_COMMIT_LOW.store(true, Ordering::Relaxed);
+        assert!(!take_exact_quad(&a, &mut bases));
+        DRAWN_COMMIT_LOW.store(false, Ordering::Relaxed);
+        assert!(take_exact_quad(&a, &mut bases));
+        assert!(!take_exact_quad(&a, &mut bases));
+
+        let mut queue = Queue::new();
+        let preload = shared(Pending::quad_of(&a));
+        assert_eq!(queue.push(&preload, QUEUED), Some(true));
+        let draw = shared(Pending::quad_of(&a));
+        assert!(Arc::ptr_eq(&preload, &draw));
+        assert_eq!(queue.push(&draw, REQUESTED), Some(false));
+        let Some(Work::Pipeline(picked)) = queue.pop(0) else {
+            panic!("missing requested variant")
+        };
+        assert!(Arc::ptr_eq(&draw, &picked));
+        assert!(queue.pop(1).is_none());
+    }
+
+    #[test]
+    fn exact_quad_rejects_compute_and_missing_graphics_even_with_history() {
+        let compute = Pending::new(
+            vec![super::super::shader("compute", b"quad compute")],
+            Some(Box::default()),
+        );
+        let missing = Pending::new(vec![super::super::shader("mesh", b"quad missing")], None);
+        let mut bases = HashSet::from([compute.key().to_owned(), missing.key().to_owned()]);
+        assert!(!take_exact_quad(&compute, &mut bases));
+        assert!(!take_exact_quad(&missing, &mut bases));
+        assert_eq!(bases.len(), 2);
+    }
+
     #[test]
     fn hot_cap_accepts_limits_off_and_unlimited() {
         assert_eq!(parse_hot_max(None), DEFAULT_HOT_MAX);
diff --git a/docs/scene-diagnostics.md b/docs/scene-diagnostics.md
index 719b11c..9dd7706 100644
--- a/docs/scene-diagnostics.md
+++ b/docs/scene-diagnostics.md
@@ -65,6 +65,20 @@ python -B .agents/skills/jaxe-performance/scripts/compare.py --activity $run --r
 python -B .agents/skills/jaxe-performance/scripts/compare.py --activity $run --require barrier_compute
 ```

+## Quad mask pipeline preload
+
+Set `JAXE_QUAD_PREWARM=exact` to try preloading the mask variants requested
+on a previous run. A graphics pipeline must match the saved base key and its
+variant must be in the first `JAXE_PRELOAD_HOT_MAX` hot entries. An empty
+history, disabled resident preload or offline precompilation leaves this
+mode idle. Unselected variants still build on demand. The default is off.
+The existing `1` mode expands earlier requests to matching render target sets.
+
+Check `quad_mask_variants` in the startup queue report and verify that
+masked draws use the prepared pipelines. Compare first-use waits, menu
+time, memory, skipped draws and LOD fades. A queue count alone cannot show
+that a pipeline was ready or that a frame finished sooner.
+
 ## Automatic paths

 | Work | Scope and fallback |
````
