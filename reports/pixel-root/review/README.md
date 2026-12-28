# Independent address and descriptor tests

Run from the BUNT checkout root with the same AMD fixture directory and pixel tools as the parent replay, a new external scratch directory and the llvmpipe ICD. The runner needs g++ with UBSan, DXC, DXV, SPIRV-Tools including spirv-opt, Vulkan headers, the loader and the Khronos validation layer.

```sh
python3 -B "$kit/review/check.py" "$PWD" "$emit/amd" "$pixel_tools" "$LVP_ICD" "$(mktemp -d)/independent"
```

The test extracts the packing lambda from the parent draw.inc. The independent CPU check uses a division bound on the remaining byte extent. It checks all four-byte width and stride steps up to 2,048 and 65,536 bytes respectively, plus a separate matrix of unaligned, overflowing, sentinel and boundary inputs. UBSan must report no error. Expected counts are 33,898,496 admitted accesses, 43,347,968 refusals with the output untouched, and 1,843,200 guarded skips. The two skip values must come from an authoritative source. Neither a stale key nor a missing descriptor proves a null view.

The direct-only Vulkan test binds exactly a 16-byte UBO and a 1,024-entry payload descriptor array. It omits GPU backing and bindings for metadata. CPU-only stride and shift arrays remain. Only descriptors 0 and 2 have executable uses. Test the converted SSBO module with its two dead declarations first. Then strip unused interfaces and variables with spirv-opt and revalidate the two remaining bindings. Both use the same inputs and oracle.

For each shader, all 1,024 slots use the same element index twice with high bits set on the slot and a four-byte shift change on the second draw. Check the payload component, depth and stencil at all 128 × 128 pixels. Seventeen negative draws per shader deliberately send the preceding offset again. They must read exactly the previous word. Both modules together cover 4,096 positive draws, 67,108,864 pixel positions and 34 negative draws per SPIR-V variant. The stripped repetition adds no new cases. These controls are synthetic, use a CPU Vulkan implementation and do not test D3D12 lifetime, device wave width or frame time.
