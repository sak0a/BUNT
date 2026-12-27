// Device and validation setup shared with the llvmpipe raster experiment.
#include "device.hpp"
#include <cstring>
#include <iomanip>

constexpr auto depth = VK_IMAGE_ASPECT_DEPTH_BIT;
constexpr auto stencil = VK_IMAGE_ASPECT_STENCIL_BIT;
constexpr auto source = VK_IMAGE_LAYOUT_TRANSFER_SRC_OPTIMAL;
constexpr auto dest = VK_IMAGE_LAYOUT_TRANSFER_DST_OPTIMAL;
constexpr auto ready = VK_IMAGE_LAYOUT_DEPTH_STENCIL_ATTACHMENT_OPTIMAL;
constexpr auto stages = VK_PIPELINE_STAGE_ALL_COMMANDS_BIT;
constexpr VkAccessFlags accessMask = VK_ACCESS_MEMORY_READ_BIT | VK_ACCESS_MEMORY_WRITE_BIT;

struct Buffer {
    VkDevice dev;
    VkBuffer handle;
    VkDeviceMemory memory;
    VkDeviceSize allocation;
    uint8_t* mapped = nullptr;

    Buffer(Device& ctx, VkDeviceSize n, bool host) : dev(ctx.dev) {
        auto b = info<VkBufferCreateInfo>(VK_STRUCTURE_TYPE_BUFFER_CREATE_INFO);
        b.size = n;
        b.usage = VK_BUFFER_USAGE_TRANSFER_SRC_BIT | VK_BUFFER_USAGE_TRANSFER_DST_BIT;
        VK(vkCreateBuffer(dev, &b, nullptr, &handle));
        VkMemoryRequirements req;
        vkGetBufferMemoryRequirements(dev, handle, &req);
        allocation = req.size;
        memory = ctx.allocate(req, host ? (VK_MEMORY_PROPERTY_HOST_VISIBLE_BIT |
                              VK_MEMORY_PROPERTY_HOST_COHERENT_BIT) : VK_MEMORY_PROPERTY_DEVICE_LOCAL_BIT);
        VK(vkBindBufferMemory(dev, handle, memory, 0));
        if (host) {
            void* p;
            VK(vkMapMemory(dev, memory, 0, n, 0, &p));
            mapped = static_cast<uint8_t*>(p);
        }
    }

    ~Buffer() {
        if (mapped) vkUnmapMemory(dev, memory);
        vkDestroyBuffer(dev, handle, nullptr);
        vkFreeMemory(dev, memory, nullptr);
    }
};

struct Image {
    VkDevice dev;
    VkImage image;
    VkImageView view;
    VkDeviceMemory memory;
    VkDeviceSize allocation;
    VkExtent3D extent;
    VkImageSubresourceRange range;
    VkImageLayout layout = VK_IMAGE_LAYOUT_UNDEFINED;

    Image(Device& ctx, VkExtent3D size, VkFormat format) : dev(ctx.dev), extent(size) {
        auto im = info<VkImageCreateInfo>(VK_STRUCTURE_TYPE_IMAGE_CREATE_INFO);
        im.imageType = VK_IMAGE_TYPE_2D;
        im.format = format;
        im.extent = size;
        im.mipLevels = im.arrayLayers = 1;
        im.samples = VK_SAMPLE_COUNT_1_BIT;
        im.usage = VK_IMAGE_USAGE_TRANSFER_SRC_BIT | VK_IMAGE_USAGE_TRANSFER_DST_BIT |
                   (format == rgba ? VK_IMAGE_USAGE_COLOR_ATTACHMENT_BIT :
                                     VK_IMAGE_USAGE_DEPTH_STENCIL_ATTACHMENT_BIT);
        VK(vkCreateImage(dev, &im, nullptr, &image));
        VkMemoryRequirements req;
        vkGetImageMemoryRequirements(dev, image, &req);
        allocation = req.size;
        memory = ctx.allocate(req, VK_MEMORY_PROPERTY_DEVICE_LOCAL_BIT);
        VK(vkBindImageMemory(dev, image, memory, 0));
        auto iv = info<VkImageViewCreateInfo>(VK_STRUCTURE_TYPE_IMAGE_VIEW_CREATE_INFO);
        iv.image = image;
        iv.viewType = VK_IMAGE_VIEW_TYPE_2D;
        iv.format = format;
        range = {depth, 0, 1, 0, 1};
        if (format == packed) range.aspectMask |= stencil;
        if (format == rgba) range.aspectMask = VK_IMAGE_ASPECT_COLOR_BIT;
        iv.subresourceRange = range;
        VK(vkCreateImageView(dev, &iv, nullptr, &view));
    }

    void change(VkCommandBuffer cmd, VkImageLayout to) {
        auto b = info<VkImageMemoryBarrier>(VK_STRUCTURE_TYPE_IMAGE_MEMORY_BARRIER);
        b.srcAccessMask = layout == VK_IMAGE_LAYOUT_UNDEFINED ? 0 : accessMask;
        b.dstAccessMask = accessMask;
        b.oldLayout = layout;
        b.newLayout = layout = to;
        b.srcQueueFamilyIndex = b.dstQueueFamilyIndex = VK_QUEUE_FAMILY_IGNORED;
        b.image = image;
        b.subresourceRange = range;
        vkCmdPipelineBarrier(cmd, stages, stages, 0, 0, nullptr, 0, nullptr, 1, &b);
    }

    void transfer(VkCommandBuffer cmd, Buffer& b, VkImageAspectFlags aspect, VkDeviceSize offset = 0) {
        VkBufferImageCopy region{};
        region.bufferOffset = offset;
        region.imageSubresource = {aspect, 0, 0, 1};
        region.imageExtent = extent;
        if (layout == dest) {
            vkCmdCopyBufferToImage(cmd, b.handle, image, dest, 1, &region);
        } else {
            require(layout == source, "unexpected transfer layout");
            vkCmdCopyImageToBuffer(cmd, image, source, b.handle, 1, &region);
        }
    }

    ~Image() {
        vkDestroyImageView(dev, view, nullptr);
        vkDestroyImage(dev, image, nullptr);
        vkFreeMemory(dev, memory, nullptr);
    }
};

static void boundary(VkCommandBuffer cmd) {
    auto b = info<VkMemoryBarrier>(VK_STRUCTURE_TYPE_MEMORY_BARRIER);
    b.srcAccessMask = b.dstAccessMask = accessMask;
    vkCmdPipelineBarrier(cmd, stages, stages, 0, 1, &b, 0, nullptr, 0, nullptr);
}

struct Arm { const char* name; bool tagged, seed, bridge; };
constexpr Arm arms[] = {{"d32", false, false, false}, {"resident", true, false, false},
                        {"seed", true, true, false}, {"bridge", true, false, true},
                        {"bridge_seed", true, true, true}};

struct Trial {
    Device& ctx;
    VkDevice dev;
    uint32_t w, h, n;
    Image plain, tagged;
    Buffer upload, result, pattern, scratch;
    VkQueryPool queries;
    VkCommandBuffer cmd{};
    std::ofstream log{"ticks.csv"};

    Trial(Device& gpu, uint32_t x, uint32_t y, unsigned blocks)
        : ctx(gpu), dev(gpu.dev), w(x), h(y), n(x*y),
          plain(gpu, {w,h,1}, d32), tagged(gpu, {w,h,1}, packed),
          upload(gpu, n*4, true), result(gpu, n*9, true),
          pattern(gpu, (n+3u)&~3u, false), scratch(gpu, n*4, false) {
        VkPhysicalDeviceProperties props;
        vkGetPhysicalDeviceProperties(ctx.gpu, &props);
        uint32_t count;
        vkGetPhysicalDeviceQueueFamilyProperties(ctx.gpu, &count, nullptr);
        std::vector<VkQueueFamilyProperties> families(count);
        vkGetPhysicalDeviceQueueFamilyProperties(ctx.gpu, &count, families.data());
        // Device selects the first graphics queue family.
        for (auto& f : families) if (f.queueFlags & VK_QUEUE_GRAPHICS_BIT) {
            require(f.timestampValidBits == 64, "need 64-bit graphics timestamps");
            break;
        }
        require(props.limits.timestampComputeAndGraphics && props.limits.timestampPeriod > 0,
                "no timestamp period");
        std::ofstream meta{"limits.txt"};
        meta << w << ' ' << h << ' ' << blocks << ' ' << std::setprecision(9)
             << props.limits.timestampPeriod << ' ' << plain.allocation << ' ' << tagged.allocation
             << ' ' << pattern.allocation << ' ' << scratch.allocation << '\n';
        meta.close();
        require(bool(meta), "metadata");
        auto p = info<VkQueryPoolCreateInfo>(VK_STRUCTURE_TYPE_QUERY_POOL_CREATE_INFO);
        p.queryType = VK_QUERY_TYPE_TIMESTAMP;
        p.queryCount = 5;
        VK(vkCreateQueryPool(dev, &p, nullptr, &queries));
        log << "block,slot,arm,start,depth_in,seed,marker,depth_out,checked_depth,checked_stencil\n";

        // Pay for host upload only once. The repeated seed reads a device-local pattern.
        constexpr uint8_t tags[]{0,5,6,3};
        std::memset(upload.mapped, 0, (n+3u)&~3u);
        for (unsigned i = 0; i < n; ++i)
            upload.mapped[i] = tags[((i%w)&1u) + 2*((i/w)&1u)];
        begin();
        VkBufferCopy copy{0, 0, (n+3u)&~3u};
        vkCmdCopyBuffer(cmd, upload.handle, pattern.handle, 1, &copy);
        boundary(cmd);
        seed();
        finish();
    }

    void begin() {
        auto a = info<VkCommandBufferAllocateInfo>(VK_STRUCTURE_TYPE_COMMAND_BUFFER_ALLOCATE_INFO);
        a.commandPool = ctx.pool;
        a.commandBufferCount = 1;
        VK(vkAllocateCommandBuffers(dev, &a, &cmd));
        auto b = info<VkCommandBufferBeginInfo>(VK_STRUCTURE_TYPE_COMMAND_BUFFER_BEGIN_INFO);
        VK(vkBeginCommandBuffer(cmd, &b));
    }

    void finish() {
        VK(vkEndCommandBuffer(cmd));
        require(!errors.load(), "invalid recording");
        auto s = info<VkSubmitInfo>(VK_STRUCTURE_TYPE_SUBMIT_INFO);
        s.commandBufferCount = 1;
        s.pCommandBuffers = &cmd;
        VK(vkQueueSubmit(ctx.queue, 1, &s, VK_NULL_HANDLE));
        VK(vkQueueWaitIdle(ctx.queue));
        vkFreeCommandBuffers(dev, ctx.pool, 1, &cmd);
    }

    void seed() {
        tagged.change(cmd, dest);
        tagged.transfer(cmd, pattern, stencil);
        tagged.change(cmd, ready);
    }

    // Depth copies between unlike depth/stencil formats go through a local buffer.
    void moveDepth(Image& from, Image& to) {
        from.change(cmd, source);
        to.change(cmd, dest);
        from.transfer(cmd, scratch, depth);
        boundary(cmd);
        to.transfer(cmd, scratch, depth);
        from.change(cmd, ready);
        to.change(cmd, ready);
    }

    void stamp(unsigned i) {
        boundary(cmd);
        vkCmdWriteTimestamp(cmd, VK_PIPELINE_STAGE_BOTTOM_OF_PIPE_BIT, queries, i);
        boundary(cmd);
    }

    // Mutation outside setup intervals. Without this a missing copy back to D32 can pass.
    void marker(Image& t, bool hasTags) {
        auto a = info<VkRenderingAttachmentInfo>(VK_STRUCTURE_TYPE_RENDERING_ATTACHMENT_INFO);
        a.imageView = t.view;
        a.imageLayout = ready;
        a.loadOp = VK_ATTACHMENT_LOAD_OP_LOAD;
        a.storeOp = VK_ATTACHMENT_STORE_OP_STORE;
        auto r = info<VkRenderingInfo>(VK_STRUCTURE_TYPE_RENDERING_INFO);
        r.renderArea.extent = {w,h};
        r.layerCount = 1;
        r.pDepthAttachment = &a;
        if (hasTags) r.pStencilAttachment = &a;
        vkCmdBeginRendering(cmd, &r);
        VkClearAttachment mark{};
        mark.aspectMask = depth;
        mark.clearValue.depthStencil.depth = 0.125f;
        VkClearRect area{{{1,1}, {w/2,h/2}}, 0, 1};
        vkCmdClearAttachments(cmd, 1, &mark, 1, &area);
        vkCmdEndRendering(cmd);
    }

    void run(unsigned block, unsigned slot, Arm arm) {
        // Vary the valid float pattern, poison destinations and keep resident tags
        // live between epochs. All preconditioning is outside the timestamps.
        for (unsigned i = 0; i < n; ++i) {
            uint32_t bits = 0x3f000000u | ((i*271u + block*31 + slot) & 0x7fffffu);
            std::memcpy(upload.mapped + 4*i, &bits, 4);
        }
        std::memset(result.mapped, 0xff, 9*n);
        auto& current = arm.tagged ? tagged : plain;
        auto& original = arm.bridge ? plain : current;
        begin();
        vkCmdResetQueryPool(cmd, queries, 0, 5);
        if (arm.seed || arm.bridge) {
            tagged.change(cmd, dest);
            auto clear = tagged.range;
            if (!arm.seed) clear.aspectMask = depth;
            VkClearDepthStencilValue poison{0.0f, 255};
            vkCmdClearDepthStencilImage(cmd, tagged.image, dest, &poison, 1, &clear);
            tagged.change(cmd, ready);
        }
        original.change(cmd, dest);
        original.transfer(cmd, upload, depth);
        original.change(cmd, ready);
        stamp(0);
        if (arm.bridge) moveDepth(plain, tagged);
        stamp(1);
        if (arm.seed) seed();
        stamp(2);
        marker(current, arm.tagged);
        stamp(3);
        if (arm.bridge) moveDepth(tagged, plain);
        stamp(4);

        original.change(cmd, source);
        original.transfer(cmd, result, depth);
        if (arm.bridge) {
            tagged.change(cmd, source);
            tagged.transfer(cmd, result, depth, 4*n);
        }
        if (arm.tagged) tagged.transfer(cmd, result, stencil, 8*n);
        auto b = info<VkMemoryBarrier>(VK_STRUCTURE_TYPE_MEMORY_BARRIER);
        b.srcAccessMask = VK_ACCESS_TRANSFER_WRITE_BIT;
        b.dstAccessMask = VK_ACCESS_HOST_READ_BIT;
        vkCmdPipelineBarrier(cmd, VK_PIPELINE_STAGE_TRANSFER_BIT, VK_PIPELINE_STAGE_HOST_BIT,
                             0, 1, &b, 0, nullptr, 0, nullptr);
        finish();

        for (unsigned y = 0; y < h; ++y) for (unsigned x = 0; x < w; ++x) {
            auto i = x + w*y;
            if (x && x <= w/2 && y && y <= h/2) {
                float value = 0.125f;
                std::memcpy(upload.mapped + 4*i, &value, 4);
            }
            unsigned a = x&1, c = y&1;
            if (arm.tagged) require(result.mapped[8*n+i] == (a | (c<<1) | ((a^c)<<2)),
                                    "stencil mismatch");
        }
        require(!std::memcmp(result.mapped, upload.mapped, 4*n), "original depth mismatch");
        if (arm.bridge)
            require(!std::memcmp(result.mapped + 4*n, upload.mapped, 4*n), "private depth mismatch");
        uint64_t ticks[5];
        VK(vkGetQueryPoolResults(dev, queries, 0, 5, sizeof(ticks), ticks, sizeof(uint64_t),
                                 VK_QUERY_RESULT_64_BIT | VK_QUERY_RESULT_WAIT_BIT));
        log << block << ',' << slot << ',' << arm.name;
        for (auto t : ticks) log << ',' << t;
        log << ',' << (arm.bridge ? 2*n : n) << ',' << (arm.tagged ? n : 0) << '\n';
    }

    ~Trial() {
        log.close();
        require(bool(log), "timestamp write");
        vkDestroyQueryPool(dev, queries, nullptr);
    }
};

#ifndef QUAD_SETUP_LIBRARY
int main(int argc, char** argv) {
    require(argc == 4, "expected width height blocks");
    auto w = std::stoul(argv[1]), h = std::stoul(argv[2]), blocks = std::stoul(argv[3]);
    require(w >= 4 && h >= 4 && w <= 4096 && h <= 4096 && w*h <= 4096*2160 &&
            blocks >= 2 && blocks <= 32, "invalid dimensions or repetitions");
    {
        Device gpu;
        Trial t(gpu, w, h, blocks);
        // Keep block zero as warmup. Rotate and reverse order within each block.
        for (unsigned b = 0; b <= blocks; ++b)
            for (unsigned j = 0; j < 10; ++j)
                t.run(b, j, arms[(b + (j < 5 ? j : 9-j)) % 5]);
    }
    require(!errors.load(), "Vulkan validation error");
}
#endif
