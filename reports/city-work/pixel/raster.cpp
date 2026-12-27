#include <vulkan/vulkan.h>
#include <array>
#include <cstdio>
#include <cstdlib>
#include <vector>
#include <cstring>
#include <cassert>
#include <fstream>
#include <algorithm>
#define CALL(x) do {auto status=(x);if(status!=VK_SUCCESS){fprintf(stderr,"line %d failed (%d)\n",__LINE__,int(status));std::exit(1);}} while(0)
constexpr unsigned N=128, A=N*N;
struct Pixel {uint32_t r,g,b,a;};
struct Result {Pixel pixel[A];float depth[A];uint8_t stencil[A];};
static_assert(sizeof(Result)==A*21);
VkInstance instance;
VkPhysicalDevice gpu;
VkDevice dev;
VkQueue q;
VkPhysicalDeviceMemoryProperties mem;
VkDeviceMemory alloc(VkMemoryRequirements req,VkMemoryPropertyFlags needed) {
    for(unsigned i=0;i<mem.memoryTypeCount;++i)
        if((req.memoryTypeBits&(1u<<i)) && (mem.memoryTypes[i].propertyFlags&needed)==needed) {
            VkMemoryAllocateInfo a={VK_STRUCTURE_TYPE_MEMORY_ALLOCATE_INFO};
            a.memoryTypeIndex=i;a.allocationSize=req.size;
            VkDeviceMemory m; CALL(vkAllocateMemory(dev,&a,nullptr,&m));return m;
        }
    std::abort();
}
struct Attachment {
    VkImage image; VkImageView view; VkDeviceMemory memory;
    VkImageAspectFlags aspect;
    void create(VkFormat format,VkImageAspectFlags asp) {
        aspect=asp;
        VkImageCreateInfo ci={VK_STRUCTURE_TYPE_IMAGE_CREATE_INFO};
        ci.imageType=VK_IMAGE_TYPE_2D; ci.extent={N,N,1}; ci.mipLevels=ci.arrayLayers=1;
        ci.format=format; ci.samples=VK_SAMPLE_COUNT_1_BIT; ci.tiling=VK_IMAGE_TILING_OPTIMAL;
        ci.usage=VK_IMAGE_USAGE_TRANSFER_SRC_BIT | (asp&VK_IMAGE_ASPECT_COLOR_BIT?VK_IMAGE_USAGE_COLOR_ATTACHMENT_BIT:VK_IMAGE_USAGE_DEPTH_STENCIL_ATTACHMENT_BIT);
        CALL(vkCreateImage(dev,&ci,nullptr,&image));
        VkMemoryRequirements req;vkGetImageMemoryRequirements(dev,image,&req);memory=alloc(req,0);CALL(vkBindImageMemory(dev,image,memory,0));
        VkImageViewCreateInfo vi={VK_STRUCTURE_TYPE_IMAGE_VIEW_CREATE_INFO};
        vi.image=image;vi.viewType=VK_IMAGE_VIEW_TYPE_2D;vi.format=format;vi.subresourceRange={aspect,0,1,0,1};
        CALL(vkCreateImageView(dev,&vi,nullptr,&view));
    }
    void destroy() {vkDestroyImageView(dev,view,nullptr);vkDestroyImage(dev,image,nullptr);vkFreeMemory(dev,memory,nullptr);}
};
VkShaderModule shader(const char* path) {
    std::ifstream f(path,std::ios::binary|std::ios::ate);assert(f.good());
    size_t len=f.tellg();std::vector<uint32_t> bytes(len/4);assert(bytes.size()*4==len);
    f.seekg(0);f.read((char*)bytes.data(),len);assert(f.good());
    VkShaderModuleCreateInfo s={VK_STRUCTURE_TYPE_SHADER_MODULE_CREATE_INFO};
    s.codeSize=len;s.pCode=bytes.data();VkShaderModule m;CALL(vkCreateShaderModule(dev,&s,nullptr,&m));return m;
}
int main() {
    VkApplicationInfo app={VK_STRUCTURE_TYPE_APPLICATION_INFO};app.apiVersion=VK_API_VERSION_1_3;
    VkInstanceCreateInfo ci={VK_STRUCTURE_TYPE_INSTANCE_CREATE_INFO};ci.pApplicationInfo=&app;
    const char* layer="VK_LAYER_KHRONOS_validation";ci.enabledLayerCount=1;ci.ppEnabledLayerNames=&layer;
    CALL(vkCreateInstance(&ci,nullptr,&instance));
    unsigned count=1;CALL(vkEnumeratePhysicalDevices(instance,&count,&gpu));assert(count==1);
    VkPhysicalDeviceSubgroupProperties sg={VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_SUBGROUP_PROPERTIES};
    VkPhysicalDeviceProperties2 props={VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_PROPERTIES_2};props.pNext=&sg;
    vkGetPhysicalDeviceProperties2(gpu,&props);
    printf("GPU %s, subgroup %u\n",props.properties.deviceName,sg.subgroupSize);
    assert(props.properties.deviceType==VK_PHYSICAL_DEVICE_TYPE_CPU);
    assert(sg.supportedOperations&VK_SUBGROUP_FEATURE_QUAD_BIT);
    vkGetPhysicalDeviceMemoryProperties(gpu,&mem);
    float priority=1.0;VkDeviceQueueCreateInfo queue={VK_STRUCTURE_TYPE_DEVICE_QUEUE_CREATE_INFO};
    queue.queueCount=1;queue.pQueuePriorities=&priority;
    VkPhysicalDeviceVulkan13Features f={VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_VULKAN_1_3_FEATURES};
    f.dynamicRendering=VK_TRUE;f.shaderDemoteToHelperInvocation=VK_TRUE;
    VkDeviceCreateInfo dc={VK_STRUCTURE_TYPE_DEVICE_CREATE_INFO};dc.pNext=&f;dc.queueCreateInfoCount=1;dc.pQueueCreateInfos=&queue;
    CALL(vkCreateDevice(gpu,&dc,nullptr,&dev));vkGetDeviceQueue(dev,0,0,&q);
    VkCommandPoolCreateInfo pc={VK_STRUCTURE_TYPE_COMMAND_POOL_CREATE_INFO};pc.flags=VK_COMMAND_POOL_CREATE_RESET_COMMAND_BUFFER_BIT;
    VkCommandPool pool;CALL(vkCreateCommandPool(dev,&pc,nullptr,&pool));
    VkCommandBufferAllocateInfo ai={VK_STRUCTURE_TYPE_COMMAND_BUFFER_ALLOCATE_INFO};ai.commandPool=pool;ai.commandBufferCount=1;
    VkCommandBuffer cmd; CALL(vkAllocateCommandBuffers(dev,&ai,&cmd));
    VkBufferCreateInfo bc={VK_STRUCTURE_TYPE_BUFFER_CREATE_INFO};bc.size=sizeof(Result);bc.usage=VK_BUFFER_USAGE_TRANSFER_DST_BIT;
    VkBuffer buf;CALL(vkCreateBuffer(dev,&bc,nullptr,&buf));
    VkMemoryRequirements req;vkGetBufferMemoryRequirements(dev,buf,&req);
    auto memory=alloc(req,VK_MEMORY_PROPERTY_HOST_COHERENT_BIT|VK_MEMORY_PROPERTY_HOST_VISIBLE_BIT);
    CALL(vkBindBufferMemory(dev,buf,memory,0));void* mapped;CALL(vkMapMemory(dev,memory,0,sizeof(Result),0,&mapped));
    VkFormat color=VK_FORMAT_R32G32B32A32_UINT,ds=VK_FORMAT_D32_SFLOAT_S8_UINT;
    Attachment target,depth;target.create(color,VK_IMAGE_ASPECT_COLOR_BIT);depth.create(ds,VK_IMAGE_ASPECT_DEPTH_BIT|VK_IMAGE_ASPECT_STENCIL_BIT);
    VkPushConstantRange range={VK_SHADER_STAGE_VERTEX_BIT|VK_SHADER_STAGE_FRAGMENT_BIT,0,8};
    VkPipelineLayoutCreateInfo li={VK_STRUCTURE_TYPE_PIPELINE_LAYOUT_CREATE_INFO};li.pushConstantRangeCount=1;li.pPushConstantRanges=&range;
    VkPipelineLayout layout;CALL(vkCreatePipelineLayout(dev,&li,nullptr,&layout));
    VkPipelineRenderingCreateInfo ri={VK_STRUCTURE_TYPE_PIPELINE_RENDERING_CREATE_INFO};ri.colorAttachmentCount=1;ri.pColorAttachmentFormats=&color;ri.depthAttachmentFormat=ri.stencilAttachmentFormat=ds;
    VkPipelineVertexInputStateCreateInfo vi={VK_STRUCTURE_TYPE_PIPELINE_VERTEX_INPUT_STATE_CREATE_INFO};
    VkPipelineInputAssemblyStateCreateInfo ia={VK_STRUCTURE_TYPE_PIPELINE_INPUT_ASSEMBLY_STATE_CREATE_INFO};ia.topology=VK_PRIMITIVE_TOPOLOGY_TRIANGLE_LIST;
    VkViewport viewport={0,0,float(N),float(N),0,1};VkRect2D rect={{0,0},{N,N}};
    VkPipelineViewportStateCreateInfo vs={VK_STRUCTURE_TYPE_PIPELINE_VIEWPORT_STATE_CREATE_INFO};vs.viewportCount=vs.scissorCount=1;vs.pViewports=&viewport;vs.pScissors=&rect;
    VkPipelineRasterizationStateCreateInfo rs={VK_STRUCTURE_TYPE_PIPELINE_RASTERIZATION_STATE_CREATE_INFO};rs.lineWidth=1;rs.cullMode=VK_CULL_MODE_NONE;
    VkPipelineMultisampleStateCreateInfo ms={VK_STRUCTURE_TYPE_PIPELINE_MULTISAMPLE_STATE_CREATE_INFO};ms.rasterizationSamples=VK_SAMPLE_COUNT_1_BIT;
    VkPipelineDepthStencilStateCreateInfo dz={VK_STRUCTURE_TYPE_PIPELINE_DEPTH_STENCIL_STATE_CREATE_INFO};
    dz.depthTestEnable=dz.depthWriteEnable=dz.stencilTestEnable=true;dz.depthCompareOp=VK_COMPARE_OP_LESS;
    dz.front=dz.back={VK_STENCIL_OP_KEEP,VK_STENCIL_OP_REPLACE,VK_STENCIL_OP_KEEP,VK_COMPARE_OP_ALWAYS,255,255,7};
    VkPipelineColorBlendAttachmentState blend={};blend.colorWriteMask=15;
    VkPipelineColorBlendStateCreateInfo cb={VK_STRUCTURE_TYPE_PIPELINE_COLOR_BLEND_STATE_CREATE_INFO};cb.attachmentCount=1;cb.pAttachments=&blend;
    VkGraphicsPipelineCreateInfo gp={VK_STRUCTURE_TYPE_GRAPHICS_PIPELINE_CREATE_INFO};gp.pNext=&ri;
    gp.layout=layout;gp.pVertexInputState=&vi;gp.pInputAssemblyState=&ia;gp.pViewportState=&vs;
    gp.pRasterizationState=&rs;gp.pMultisampleState=&ms;gp.pDepthStencilState=&dz;gp.pColorBlendState=&cb;
    VkPipeline pipelines[3];
    for(unsigned arm=0;arm<3;arm++) {
        char file[16];snprintf(file,sizeof file,"ps%u.spv",arm);
        auto vert=shader("vert.spv"),frag=shader(file);
        VkPipelineShaderStageCreateInfo stages[]={
            {VK_STRUCTURE_TYPE_PIPELINE_SHADER_STAGE_CREATE_INFO,nullptr,0,VK_SHADER_STAGE_VERTEX_BIT,vert,"vert"},
            {VK_STRUCTURE_TYPE_PIPELINE_SHADER_STAGE_CREATE_INFO,nullptr,0,VK_SHADER_STAGE_FRAGMENT_BIT,frag,"ps"}};
        gp.stageCount=2;gp.pStages=stages;
        CALL(vkCreateGraphicsPipelines(dev,VK_NULL_HANDLE,1,&gp,nullptr,&pipelines[arm]));
        vkDestroyShaderModule(dev,vert,nullptr);vkDestroyShaderModule(dev,frag,nullptr);
    }
    auto render=[&](unsigned arm,unsigned mask,unsigned shape,Result& out) {
        CALL(vkResetCommandBuffer(cmd,0));
        VkCommandBufferBeginInfo begin={VK_STRUCTURE_TYPE_COMMAND_BUFFER_BEGIN_INFO};CALL(vkBeginCommandBuffer(cmd,&begin));
        auto transition=[&](Attachment a,bool first) {
            VkImageMemoryBarrier m={VK_STRUCTURE_TYPE_IMAGE_MEMORY_BARRIER};
            m.srcQueueFamilyIndex=m.dstQueueFamilyIndex=VK_QUEUE_FAMILY_IGNORED;
            m.image=a.image;m.subresourceRange={a.aspect,0,1,0,1};
            m.oldLayout=first?VK_IMAGE_LAYOUT_UNDEFINED:VK_IMAGE_LAYOUT_GENERAL;
            m.newLayout=first?VK_IMAGE_LAYOUT_GENERAL:VK_IMAGE_LAYOUT_TRANSFER_SRC_OPTIMAL;
            m.srcAccessMask=first?0:VK_ACCESS_MEMORY_WRITE_BIT;
            m.dstAccessMask=first?VK_ACCESS_MEMORY_WRITE_BIT|VK_ACCESS_MEMORY_READ_BIT:VK_ACCESS_TRANSFER_READ_BIT;
            vkCmdPipelineBarrier(cmd,VK_PIPELINE_STAGE_ALL_COMMANDS_BIT,VK_PIPELINE_STAGE_ALL_COMMANDS_BIT,0,0,nullptr,0,nullptr,1,&m);
        };
        transition(target,true);transition(depth,true);
        VkRenderingAttachmentInfo col={VK_STRUCTURE_TYPE_RENDERING_ATTACHMENT_INFO};col.imageView=target.view;
        col.imageLayout=VK_IMAGE_LAYOUT_GENERAL;col.loadOp=VK_ATTACHMENT_LOAD_OP_CLEAR;col.storeOp=VK_ATTACHMENT_STORE_OP_STORE;
        for(auto& d: col.clearValue.color.uint32)d=0xdeadbeef;
        VkRenderingAttachmentInfo z=col;z.imageView=depth.view;z.clearValue.depthStencil={1,0};
        VkRenderingInfo render={VK_STRUCTURE_TYPE_RENDERING_INFO};render.renderArea=rect;render.layerCount=1;
        render.colorAttachmentCount=1;render.pColorAttachments=&col;render.pDepthAttachment=&z;render.pStencilAttachment=&z;
        vkCmdBeginRendering(cmd,&render);vkCmdBindPipeline(cmd,VK_PIPELINE_BIND_POINT_GRAPHICS,pipelines[arm]);
        unsigned push[]={mask,shape};vkCmdPushConstants(cmd,layout,range.stageFlags,0,sizeof push,push);
        vkCmdDraw(cmd,3,shape?256:1,0,0);vkCmdEndRendering(cmd);
        transition(target,false);transition(depth,false);
        auto copy=[&](Attachment a,VkImageAspectFlags aspect,size_t off) {
            VkBufferImageCopy reg={};reg.bufferOffset=off;reg.imageSubresource={aspect,0,0,1};reg.imageExtent={N,N,1};
            vkCmdCopyImageToBuffer(cmd,a.image,VK_IMAGE_LAYOUT_TRANSFER_SRC_OPTIMAL,buf,1,&reg);
        };
        copy(target,VK_IMAGE_ASPECT_COLOR_BIT,0);copy(depth,VK_IMAGE_ASPECT_DEPTH_BIT,sizeof(Pixel)*A);
        copy(depth,VK_IMAGE_ASPECT_STENCIL_BIT,(sizeof(Pixel)+4)*A);
        VkMemoryBarrier read={VK_STRUCTURE_TYPE_MEMORY_BARRIER};
        read.srcAccessMask=VK_ACCESS_TRANSFER_WRITE_BIT;read.dstAccessMask=VK_ACCESS_HOST_READ_BIT;
        vkCmdPipelineBarrier(cmd,VK_PIPELINE_STAGE_TRANSFER_BIT,VK_PIPELINE_STAGE_HOST_BIT,0,1,&read,0,nullptr,0,nullptr);
        CALL(vkEndCommandBuffer(cmd));VkSubmitInfo sub={VK_STRUCTURE_TYPE_SUBMIT_INFO};sub.commandBufferCount=1;sub.pCommandBuffers=&cmd;
        CALL(vkQueueSubmit(q,1,&sub,VK_NULL_HANDLE));CALL(vkQueueWaitIdle(q));memcpy(&out,mapped,sizeof out);
    };
    static Result a,b,bad,reference;
    unsigned errors=0,neg=0,cases=0;
    for(unsigned sh=0;sh<5;++sh) {
        render(0,15,sh,reference);
        unsigned eligible[4]{},total=0,pixel=0;
        for(unsigned i=0;i<A;++i)pixel+=reference.stencil[i]!=0;
        assert(pixel>0);
        for(unsigned mask=0;mask<=15;++mask) {
            render(0,mask,sh,a);render(1,mask,sh,b);render(2,mask,sh,bad);
            ++cases;
            if(memcmp(&a,&b,sizeof a)!=0)++errors;
            if(memcmp(&a,&bad,sizeof a)!=0)++neg;
            unsigned dropped=0,quads=0;
            for(unsigned y=0;y<N;y+=2)for(unsigned x=0;x<N;x+=2) {
                unsigned cover=0;
                for(unsigned j=0;j<4;j++) {
                    unsigned k=(y+(j>>1))*N+x+(j&1); const bool hit=reference.stencil[k]!=0;
                    if(hit)cover|=1u<<j;
                    bool kept=hit && ((mask>>j)&1);
                    assert(a.stencil[k]==(kept?7:0) && a.depth[k]==(kept?0.25f:1.0f));
                    if(kept)assert(memcmp(&a.pixel[k],&reference.pixel[k],sizeof(Pixel))==0);
                }
                if(cover){++quads;if(!(cover&mask))++dropped;}
            }
            total=quads;
            if(mask==1)eligible[0]=dropped;
            if(mask==5)eligible[1]=dropped;
            if(mask==9)eligible[2]=dropped;
            if(mask==7)eligible[3]=dropped;
        }
        printf("shape %u pixels %u quads %u masked-out by 1/5/9/7 %u %u %u %u\n",sh,pixel,total,eligible[0],eligible[1],eligible[2],eligible[3]);
    }
    printf("%u pairs, %u mismatches, bad top-row test differed on %u controls\n",cases,errors,neg);
    vkUnmapMemory(dev,memory);vkDestroyBuffer(dev,buf,nullptr);vkFreeMemory(dev,memory,nullptr);
    for(auto p:pipelines)vkDestroyPipeline(dev,p,nullptr);
    vkDestroyPipelineLayout(dev,layout,nullptr);target.destroy();depth.destroy();
    vkDestroyCommandPool(dev,pool,nullptr);vkDestroyDevice(dev,nullptr);vkDestroyInstance(instance,nullptr);
    return errors||!neg;
}
