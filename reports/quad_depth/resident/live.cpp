#define QUAD_SETUP_LIBRARY
#include "../setup/setup.cpp"
#include "policy.hpp"
#include "pipeline.hpp"

enum class Fault { None, SkipSeed, Clobber, IgnoreCut, StaleColor };
struct Event {
    unsigned list, mask, step;
    bool cut = false, missing = false, query = false;
};
// Each list is submitted before the next is recorded. Smaller steps are
// farther away. Equal and hidden samples are intentional.
constexpr Event trace[] = {
    {0, 7, 1, false, true}, {0, 15, 2}, {0, 13, 3, true},
    {1, 1, 4}, {1, 2, 5}, {1, 3, 6}, {1, 4, 7}, {1, 5, 8}, {1, 5, 8},
    {2, 6, 9}, {2, 7, 10}, {2, 9, 11, false, false, true}, {2, 8, 12},
    {2, 9, 13}, {2, 14, 14, true}, {2, 10, 15}, {2, 11, 16}, {2, 0, 17},
    {3, 5, 1, false, true}, {3, 12, 18}, {3, 13, 19}, {3, 14, 20}, {3, 7, 1}
};
constexpr unsigned count = sizeof(trace) / sizeof(*trace);
constexpr unsigned lists = 4;
constexpr auto colorLayout = VK_IMAGE_LAYOUT_COLOR_ATTACHMENT_OPTIMAL;

struct Result {
    std::vector<uint8_t> pixels;
    std::vector<uint64_t> samples;
    uint64_t allocation = 0;
    unsigned seeds = 0, reuses = 0, badTags = 0;
};

static void render(Pipelines& ps, VkCommandBuffer cmd, Image& color, Image& z, bool priv,
                   VkPipeline pipe, float value, unsigned mask, Test test,
                   VkQueryPool queries, unsigned index, bool stale = false) {
    auto attachment = info<VkRenderingAttachmentInfo>(VK_STRUCTURE_TYPE_RENDERING_ATTACHMENT_INFO);
    attachment.loadOp = VK_ATTACHMENT_LOAD_OP_LOAD;
    attachment.storeOp = VK_ATTACHMENT_STORE_OP_STORE;
    auto c = attachment;
    c.imageView = color.view;
    c.imageLayout = colorLayout;
    attachment.imageView = z.view;
    attachment.imageLayout = ready;
    auto r = info<VkRenderingInfo>(VK_STRUCTURE_TYPE_RENDERING_INFO);
    r.renderArea.extent = {z.extent.width, z.extent.height};
    r.layerCount = r.colorAttachmentCount = 1;
    r.pColorAttachments = &c;
    r.pDepthAttachment = &attachment;
    if (priv) r.pStencilAttachment = &attachment;
    VkViewport viewport{0,0,float(z.extent.width),float(z.extent.height),value,value};
    vkCmdBeginRendering(cmd, &r);
    vkCmdBindPipeline(cmd, VK_PIPELINE_BIND_POINT_GRAPHICS, pipe);
    vkCmdSetViewport(cmd, 0, 1, &viewport);
    vkCmdSetScissor(cmd, 0, 1, &r.renderArea);
    float blend[] = {0, 0, 0, stale ? 0.f : (index+1)/32.f};
    vkCmdSetBlendConstants(cmd, blend);
    if (test.key) vkCmdSetStencilReference(cmd, VK_STENCIL_FACE_FRONT_AND_BACK, test.reference);
    else vkCmdPushConstants(cmd, ps.ctx.layout, VK_SHADER_STAGE_FRAGMENT_BIT, 0, 4, &mask);
    if (queries) vkCmdBeginQuery(cmd, queries, index, VK_QUERY_CONTROL_PRECISE_BIT);
    ps.ctx.draw(cmd, 1, 1, 1);
    if (queries) vkCmdEndQuery(cmd, queries, index);
    if (test.key) vkCmdSetStencilReference(cmd, VK_STENCIL_FACE_FRONT_AND_BACK, 0);
    vkCmdEndRendering(cmd);
    boundary(cmd);
}

struct Case { unsigned w, h; bool snapshots, reverse, lose; };

static Result run(Pipelines& ps, Owner& owner, uint64_t id, Case t, bool request,
                  Fault fault = Fault::None) {
    Result out;
    auto& ctx = ps.ctx;
    auto dev = ctx.dev;
    const bool priv = owner.acquire(id, request ? evidence(2047) : Lifetime{});
    require(priv == request, "lifetime decision");
    const unsigned n = t.w * t.h, stride = (n * 9 + 3) & ~3u;
    Image z(ctx, {t.w,t.h,1}, priv ? packed : d32);
    Image color(ctx, z.extent, rgba);
    out.allocation = z.allocation;
    Buffer audit(ctx, stride * (t.snapshots ? count : 1), true);
    bool initialized[count]{};
    VkQueryPool queries{};
    if (t.snapshots) {
        auto q = info<VkQueryPoolCreateInfo>(VK_STRUCTURE_TYPE_QUERY_POOL_CREATE_INFO);
        q.queryType = VK_QUERY_TYPE_OCCLUSION;
        q.queryCount = count;
        VK(vkCreateQueryPool(dev, &q, nullptr, &queries));
    }
    VkCommandBuffer commands[lists];
    auto alloc = info<VkCommandBufferAllocateInfo>(VK_STRUCTURE_TYPE_COMMAND_BUFFER_ALLOCATE_INFO);
    alloc.commandPool = ctx.pool;
    alloc.commandBufferCount = lists;
    VK(vkAllocateCommandBuffers(dev, &alloc, commands));
    auto f = info<VkFenceCreateInfo>(VK_STRUCTURE_TYPE_FENCE_CREATE_INFO);
    VkFence fence;
    VK(vkCreateFence(dev, &f, nullptr, &fence));
    unsigned i = 0;
    for (unsigned list = 0; list < lists; ++list) {
        auto rec = owner.record(id);
        auto cmd = commands[list];
        auto begin = info<VkCommandBufferBeginInfo>(VK_STRUCTURE_TYPE_COMMAND_BUFFER_BEGIN_INFO);
        VK(vkBeginCommandBuffer(cmd, &begin));
        if (list == 0 && queries) vkCmdResetQueryPool(cmd, queries, 0, count);
        // A fresh color target at the first tagged pass makes missing RGB
        // writes visible even if list zero already painted identical pixels.
        if (list <= 1) {
            color.change(cmd, dest);
            VkClearColorValue black{};
            vkCmdClearColorImage(cmd, color.image, dest, &black, 1, &color.range);
            color.change(cmd, colorLayout);
        }
        const bool clear = list == 0 || list == 2;
        const bool lost = priv && t.lose && list == 3;
        if (clear || lost) {
            z.change(cmd, dest);
            VkClearDepthStencilValue poison{t.reverse ? 0.f : 1.f, 255};
            auto range = z.range;
            if (lost) range.aspectMask = stencil;
            else if (list && fault != Fault::Clobber) range.aspectMask = depth;
            vkCmdClearDepthStencilImage(cmd, z.image, dest, &poison, 1, &range);
            z.change(cmd, ready);
            if (clear) rec.clearDepth();
            if (lost) rec.loseTags();
        }
        for (; i < count && trace[i].list == list; ++i) {
            auto e = trace[i];
            auto facts = drawInfo(e.mask);
            facts.noOtherKill = !e.cut || fault == Fault::IgnoreCut;
            facts.variantReady = !e.missing;
            facts.noGuestQueries = !e.query;
            auto plan = rec.draw(facts);
            if (plan == Plan::Initialize && fault != Fault::SkipSeed) {
                render(ps, cmd, color, z, priv, ps.seed, 0, 0, {}, {}, 0);
                ++out.seeds;
            }
            if (plan == Plan::Reuse) ++out.reuses;
            initialized[i] = rec.initialized();
            Test test = plan == Plan::Ordinary ? Test{} : selectTest(e.mask);
            auto pipe = test.key ? ps.tagged[t.reverse][test.key] : ps.plain[t.reverse][priv][e.cut];
            float v = e.step / 32.f;
            render(ps, cmd, color, z, priv, pipe, t.reverse ? v : 1-v, e.mask, test, queries, i,
                   test.key && fault == Fault::StaleColor);
            if (t.snapshots || i+1 == count) {
                const auto offset = t.snapshots ? stride*i : 0;
                color.change(cmd, source);
                z.change(cmd, source);
                color.transfer(cmd, audit, VK_IMAGE_ASPECT_COLOR_BIT, offset);
                z.transfer(cmd, audit, depth, offset + 4*n);
                if (priv) z.transfer(cmd, audit, stencil, offset + 8*n);
                color.change(cmd, colorLayout);
                z.change(cmd, ready);
            }
        }
        if (list+1 == lists) {
            auto host = info<VkMemoryBarrier>(VK_STRUCTURE_TYPE_MEMORY_BARRIER);
            host.srcAccessMask = VK_ACCESS_TRANSFER_WRITE_BIT;
            host.dstAccessMask = VK_ACCESS_HOST_READ_BIT;
            vkCmdPipelineBarrier(cmd, VK_PIPELINE_STAGE_TRANSFER_BIT, VK_PIPELINE_STAGE_HOST_BIT,
                                 0, 1, &host, 0, nullptr, 0, nullptr);
        }
        VK(vkEndCommandBuffer(cmd));
        auto submit = info<VkSubmitInfo>(VK_STRUCTURE_TYPE_SUBMIT_INFO);
        submit.commandBufferCount = 1;
        submit.pCommandBuffers = &commands[list];
        auto serial = lists*id + list + 1;
        owner.check(rec, serial);
        VK(vkQueueSubmit(ctx.queue, 1, &submit, list+1 == lists ? fence : VK_NULL_HANDLE));
        owner.submit(rec, serial);
    }
    require(i == count, "short trace");
    VK(vkWaitForFences(dev, 1, &fence, VK_TRUE, UINT64_MAX));
    owner.retire(id, lists*(id+1));
    if (queries) {
        out.samples.resize(count);
        VK(vkGetQueryPoolResults(dev, queries, 0, count, 8*count, out.samples.data(), 8, VK_QUERY_RESULT_64_BIT));
        vkDestroyQueryPool(dev, queries, nullptr);
    }
    for (unsigned j = t.snapshots ? 0 : count-1; j < count; ++j) {
        const auto p = audit.mapped + (t.snapshots ? stride*j : 0);
        out.pixels.insert(out.pixels.end(), p, p+8*n);
        if (priv)
            for (unsigned y = 0; y < t.h; ++y)
                for (unsigned x = 0; x < t.w; ++x) {
                    auto tag = initialized[j] ? tags[(x&1) + 2*(y&1)] : 255;
                    out.badTags += p[8*n + y*t.w + x] != tag;
                }
    }
    vkFreeCommandBuffers(dev, ctx.pool, lists, commands);
    vkDestroyFence(dev, fence, nullptr);
    return out;
}

int main() {
    policy();
    {
        Device ctx;
        Pipelines ps(ctx);
        Owner baseline, candidate;
        uint64_t id = 0;
        std::ofstream log("lifetimes.csv");
        log << "w,h,snapshots,reverse,lose,draws,seeds,reuses,plain_bytes,private_bytes\n";
        for (auto size : {VkExtent2D{64,64}, VkExtent2D{65,47}, VkExtent2D{1920,1080}})
            for (bool reverse : {false,true})
                for (bool lose : {false,true}) {
                    if (size.width == 1920 && (reverse || lose)) continue;
                    Result detailed;
                    for (bool snap : {true,false}) {
                        if (snap && size.width == 1920) continue;
                        Case t{size.width,size.height,snap,reverse,lose};
                        auto a = run(ps, baseline, ++id, t, false);
                        auto b = run(ps, candidate, id, t, true);
                        require(a.pixels == b.pixels && !b.badTags, "color, depth or tag mismatch");
                        require(a.samples == b.samples, "occlusion mismatch");
                        if (snap) {
                            for (unsigned j = 0; j < count; ++j)
                                require(bool(a.samples[j]) == (j != 8 && j != 17 && j != 18 && j != 22),
                                        "unexpected visible draw");
                            detailed = a;
                        } else if (!detailed.pixels.empty()) {
                            require(std::equal(a.pixels.begin(), a.pixels.end(),
                                               detailed.pixels.end()-a.pixels.size()), "diagnostic perturbation");
                        }
                        log << t.w << ',' << t.h << ',' << snap << ',' << reverse << ',' << lose << ','
                            << count << ',' << b.seeds << ',' << b.reuses << ','
                            << a.allocation << ',' << b.allocation << '\n';
                    }
                }
        Case t{64,64,true,false,false};
        auto good = run(ps, baseline, ++id, t, false);
        for (auto fault : {Fault::SkipSeed, Fault::Clobber, Fault::IgnoreCut, Fault::StaleColor}) {
            auto bad = run(ps, candidate, ++id, t, true, fault);
            require(bad.pixels != good.pixels && (bad.samples == good.samples) == (fault == Fault::StaleColor), "undetected fault");
            require((bad.badTags != 0) == (fault == Fault::SkipSeed || fault == Fault::Clobber), "fault classification");
        }
    }
    require(!errors, "validation errors");
    std::puts("policy, images, queries and four negative controls passed");
}
