#include "dxil_spirv_c.h"
#include <cstdint>
#include <fstream>
#include <iterator>
#include <string>
#include <stdexcept>
#include <vector>

// Adapted from the typed mesh probe. Bind just these replacement pixels.
static dxil_spv_bool srv(void *mode, const dxil_spv_d3d_binding *b,
                         dxil_spv_srv_vulkan_binding *r) {
    *r = {};
    auto &dst = r->buffer_binding;
    if (b->register_index == UINT32_MAX && b->register_space == UINT32_MAX &&
        b->range_size == UINT32_MAX) {
        dst.bindless.use_heap = DXIL_SPV_TRUE;
        switch (b->kind) {
            case DXIL_SPV_RESOURCE_KIND_TYPED_BUFFER: dst.binding = 1; return DXIL_SPV_TRUE;
            case DXIL_SPV_RESOURCE_KIND_RAW_BUFFER: dst.binding = 2; break;
            case DXIL_SPV_RESOURCE_KIND_TEXTURE_1D: dst.binding = 10; return DXIL_SPV_TRUE;
            case DXIL_SPV_RESOURCE_KIND_TEXTURE_2D: dst.binding = 11; return DXIL_SPV_TRUE;
            case DXIL_SPV_RESOURCE_KIND_TEXTURE_3D: dst.binding = 12; return DXIL_SPV_TRUE;
            case DXIL_SPV_RESOURCE_KIND_TEXTURE_2D_ARRAY: dst.binding = 13; return DXIL_SPV_TRUE;
            default: return DXIL_SPV_FALSE;
        }
    } else if (b->register_space == 8 && b->register_index == 1 &&
               b->kind == DXIL_SPV_RESOURCE_KIND_TYPED_BUFFER) {
        dst.binding = 15;
        return DXIL_SPV_TRUE;
    } else if (b->register_space == 8 && b->register_index == 0) {
        dst.binding = 14;
    } else if (b->register_space == 1 && (b->register_index >= 252 && b->register_index <= 255)) {
        dst.binding = 3 + b->register_index - 252;
    } else {
        return DXIL_SPV_FALSE;
    }
    if (mode)
        dst.descriptor_type = DXIL_SPV_VULKAN_DESCRIPTOR_TYPE_SSBO;
    return b->kind == DXIL_SPV_RESOURCE_KIND_RAW_BUFFER ? DXIL_SPV_TRUE : DXIL_SPV_FALSE;
}
static dxil_spv_bool smp(void *, const dxil_spv_d3d_binding *b,
                         dxil_spv_vulkan_binding *r) {
    *r = {};
    r->binding = 7 + b->register_index;
    return b->register_space == 0 && b->register_index < 3 ? DXIL_SPV_TRUE : DXIL_SPV_FALSE;
}
static dxil_spv_bool cbv(void *, const dxil_spv_d3d_binding *b,
                         dxil_spv_cbv_vulkan_binding *r) {
    *r = {};
    return b->register_space == 0 && b->register_index == 0 ? DXIL_SPV_TRUE : DXIL_SPV_FALSE;
}
static void check(dxil_spv_result r) {
    if (r != DXIL_SPV_SUCCESS)
        throw std::runtime_error("dxil-spirv error " + std::to_string(int(r)));
}
int main(int argc, char **argv) {
    if (argc != 4) return 2;
    std::ifstream in(argv[1], std::ios::binary);
    if (!in) return 3;
    std::vector<char> code{std::istreambuf_iterator<char>(in), {}};
    dxil_spv_parsed_blob blob;
    dxil_spv_converter cv;
    dxil_spv_compiled_spirv spv;
    dxil_spv_begin_thread_allocator_context();
    check(dxil_spv_parse_dxil_blob(code.data(), code.size(), &blob));
    check(dxil_spv_create_converter(blob, &cv));
    dxil_spv_converter_set_srv_remapper(cv, srv, std::string(argv[3]) == "ssbo" ? argv : nullptr);
    dxil_spv_converter_set_cbv_remapper(cv, cbv, nullptr);
    dxil_spv_converter_set_sampler_remapper(cv, smp, nullptr);
    check(dxil_spv_converter_run(cv));
    check(dxil_spv_converter_get_compiled_spirv(cv, &spv));
    std::ofstream out(argv[2], std::ios::binary);
    out.write(static_cast<const char*>(spv.data), spv.size);
    out.close();
    dxil_spv_converter_free(cv);
    dxil_spv_parsed_blob_free(blob);
    dxil_spv_end_thread_allocator_context();
    return out ? 0 : 4;
}
