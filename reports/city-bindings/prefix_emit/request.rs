let dir = std::path::PathBuf::from(std::env::var_os("WAVE_GUEST_OUT").unwrap());
        let w = if wave64 {64} else {32};
        let k = if masked {"masked"} else {"plain"};
        let file = format!("w{w}-{k}-{count}.dxil");
        let base = dir.parent().unwrap().join("control").join(&file);
        assert_eq!(std::fs::read(base).unwrap(), control);
        for unknown in [
            b"BUNT_PIXEL_METADATA_V2 t1 space8 R32G32_UINT 1023 stride shift\n" as &[u8],
            b"BUNT_PIXEL_METADATA_V2 t1 space8 R32G32_UINT 1024 shift stride\n",
            b"BUNT_PIXEL_METADATA_V2 t1 space8 R32G32_UINT 1024 stride shift",
        ] {
            let (rejected, abi) = lower::lower_request(&parts, false, Some(unknown)).unwrap();
            assert!(abi.is_none());
            assert_eq!(rejected.dxil, control);
        }
        let (v1, abi1) = lower::lower_request(&parts, false, Some(lower::PAIR_ABI)).unwrap();
        let (v2, abi2) = lower::lower_request(&parts, false, Some(lower::PREFIX_ABI)).unwrap();
        let profile = std::env::var("JAXE_TEST_PROFILE").unwrap();
        let full = match profile.as_str() {
            "generic" => count != 1,
            "amd" => true,
            "rdna2" => false,
            _ => panic!(),
        };
        let prefix = full && count < 2;
        assert_eq!(abi1, full.then_some(lower::PAIR_ABI));
        assert_eq!(abi2, prefix.then_some(lower::PREFIX_ABI));
        assert_eq!(v1.dxil == control, !full);
        assert_eq!(v2.dxil == control, !prefix);
        if prefix {
            assert_eq!(v2.dxil, v1.dxil);
        }
        std::fs::write(dir.join(file).with_extension("v1"), &v1.dxil).unwrap();
        (v2.dxil, abi2)
