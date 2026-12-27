// Adapted from the companion pixel_next metadata.cpp.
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
    vkGetPhysicalDeviceMemoryProperties(gpu,&mem);
    float priority=1.0;VkDeviceQueueCreateInfo queue={VK_STRUCTURE_TYPE_DEVICE_QUEUE_CREATE_INFO};
    queue.queueCount=1;queue.pQueuePriorities=&priority;
    VkPhysicalDeviceVulkan13Features f={VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_VULKAN_1_3_FEATURES};
    f.maintenance4=VK_TRUE;
    VkDeviceCreateInfo dc={VK_STRUCTURE_TYPE_DEVICE_CREATE_INFO};dc.pNext=&f;dc.queueCreateInfoCount=1;dc.pQueueCreateInfos=&queue;
    CALL(vkCreateDevice(gpu,&dc,nullptr,&dev));vkGetDeviceQueue(dev,0,0,&q);
    VkCommandPoolCreateInfo pc={VK_STRUCTURE_TYPE_COMMAND_POOL_CREATE_INFO};pc.flags=VK_COMMAND_POOL_CREATE_RESET_COMMAND_BUFFER_BIT;
    VkCommandPool pool;CALL(vkCreateCommandPool(dev,&pc,nullptr,&pool));
    VkCommandBufferAllocateInfo ai={VK_STRUCTURE_TYPE_COMMAND_BUFFER_ALLOCATE_INFO};ai.commandPool=pool;ai.commandBufferCount=1;
    VkCommandBuffer cmd; CALL(vkAllocateCommandBuffers(dev,&ai,&cmd));
constexpr uint32_t N=1U<<21, n=N+64, cbv=(1U<<30)-1;
    constexpr size_t bytes=(5*N+2*n)*sizeof(uint32_t);
    VkBufferCreateInfo bc={VK_STRUCTURE_TYPE_BUFFER_CREATE_INFO};bc.size=bytes;bc.usage=VK_BUFFER_USAGE_STORAGE_BUFFER_BIT|VK_BUFFER_USAGE_UNIFORM_TEXEL_BUFFER_BIT;
    VkBuffer buf;CALL(vkCreateBuffer(dev,&bc,nullptr,&buf));
    VkMemoryRequirements req;vkGetBufferMemoryRequirements(dev,buf,&req);
    auto memory=alloc(req,VK_MEMORY_PROPERTY_HOST_COHERENT_BIT|VK_MEMORY_PROPERTY_HOST_VISIBLE_BIT);
    CALL(vkBindBufferMemory(dev,buf,memory,0));void* mapped;CALL(vkMapMemory(dev,memory,0,bytes,0,&mapped));
    auto data=static_cast<uint32_t*>(mapped);
    VkBufferViewCreateInfo vc={VK_STRUCTURE_TYPE_BUFFER_VIEW_CREATE_INFO};
    vc.buffer=buf;vc.format=VK_FORMAT_R32G32_UINT;vc.offset=3*N*sizeof(uint32_t);vc.range=2*N*sizeof(uint32_t);
    VkBufferView paired;CALL(vkCreateBufferView(dev,&vc,nullptr,&paired));
    VkDescriptorSetLayoutBinding bindings[]={
        {0,VK_DESCRIPTOR_TYPE_STORAGE_BUFFER,1,VK_SHADER_STAGE_COMPUTE_BIT,nullptr},
        {1,VK_DESCRIPTOR_TYPE_UNIFORM_TEXEL_BUFFER,1,VK_SHADER_STAGE_COMPUTE_BIT,nullptr}};
    VkDescriptorSetLayoutCreateInfo di={VK_STRUCTURE_TYPE_DESCRIPTOR_SET_LAYOUT_CREATE_INFO};di.bindingCount=2;di.pBindings=bindings;
    VkDescriptorSetLayout desc;CALL(vkCreateDescriptorSetLayout(dev,&di,nullptr,&desc));
    VkDescriptorPoolSize ps[]={{VK_DESCRIPTOR_TYPE_STORAGE_BUFFER,1},{VK_DESCRIPTOR_TYPE_UNIFORM_TEXEL_BUFFER,1}};
    VkDescriptorPoolCreateInfo pi={VK_STRUCTURE_TYPE_DESCRIPTOR_POOL_CREATE_INFO};pi.maxSets=1;pi.poolSizeCount=2;pi.pPoolSizes=ps;
    VkDescriptorPool dp;CALL(vkCreateDescriptorPool(dev,&pi,nullptr,&dp));
    VkDescriptorSetAllocateInfo allocInfo={VK_STRUCTURE_TYPE_DESCRIPTOR_SET_ALLOCATE_INFO};allocInfo.descriptorPool=dp;
    allocInfo.descriptorSetCount=1;allocInfo.pSetLayouts=&desc;
    VkDescriptorSet ds;CALL(vkAllocateDescriptorSets(dev,&allocInfo,&ds));
    VkDescriptorBufferInfo bi={buf,0,bytes};
    VkWriteDescriptorSet upd={VK_STRUCTURE_TYPE_WRITE_DESCRIPTOR_SET};upd.dstSet=ds;upd.descriptorCount=1;
    upd.descriptorType=VK_DESCRIPTOR_TYPE_STORAGE_BUFFER;upd.pBufferInfo=&bi;vkUpdateDescriptorSets(dev,1,&upd,0,nullptr);
    upd.descriptorType=VK_DESCRIPTOR_TYPE_UNIFORM_TEXEL_BUFFER;upd.pBufferInfo=nullptr;
    upd.pTexelBufferView=&paired;upd.dstBinding=1;vkUpdateDescriptorSets(dev,1,&upd,0,nullptr);
    VkPipelineLayoutCreateInfo li={VK_STRUCTURE_TYPE_PIPELINE_LAYOUT_CREATE_INFO};li.setLayoutCount=1;li.pSetLayouts=&desc;
    VkPipelineLayout layout;CALL(vkCreatePipelineLayout(dev,&li,nullptr,&layout));
    for(unsigned epoch=0;epoch<2;++epoch){
        // Publish a complete snapshot before recording the next epoch.
        for(uint32_t i=0;i<N;++i){
            auto u=i*2654435761U+epoch;
            auto stride=u&0x3ffffffeU,shift=(u>>8)&12U;
            switch(u%16){
                case 0: stride=0;shift=0;break;
                case 1: stride=cbv;shift=0;break;
                case 2: stride=0;shift=128;break;
                case 3: stride=1;break;
                case 4: stride=4;break;
            }
            // Exercise full 32-bit words. Deliberately rule out a lossy shortcut.
            if (u%16==5) {stride=0xffffffffU;shift=0x80000000U;}
            if (u%16==6) {stride=0x80000000U;shift=0xffffffffU;}
            data[i]=data[3*N+2*i]=stride;
            data[N+i]=data[3*N+2*i+1]=shift;

        }
        for(int mode : {0,2,4,5}){
            std::fill(data+5*N,data+5*N+2*n,0xdeadbeefU);
            std::ifstream in("meta"+std::to_string(mode)+".spv",std::ios::binary|std::ios::ate);
            auto size=in.tellg();assert(size>0 && size%4==0);
            std::vector<uint32_t> code(size/4);in.seekg(0);in.read(reinterpret_cast<char*>(code.data()),size);
            VkShaderModuleCreateInfo si={VK_STRUCTURE_TYPE_SHADER_MODULE_CREATE_INFO};si.codeSize=size;si.pCode=code.data();
            VkShaderModule mod;CALL(vkCreateShaderModule(dev,&si,nullptr,&mod));
            VkComputePipelineCreateInfo pc={VK_STRUCTURE_TYPE_COMPUTE_PIPELINE_CREATE_INFO};pc.layout=layout;
            pc.stage.sType=VK_STRUCTURE_TYPE_PIPELINE_SHADER_STAGE_CREATE_INFO;pc.stage.module=mod;
            pc.stage.stage=VK_SHADER_STAGE_COMPUTE_BIT;pc.stage.pName="main";
            VkPipeline pipeline;CALL(vkCreateComputePipelines(dev,VK_NULL_HANDLE,1,&pc,nullptr,&pipeline));
            VkCommandBufferBeginInfo begin={VK_STRUCTURE_TYPE_COMMAND_BUFFER_BEGIN_INFO};
            CALL(vkBeginCommandBuffer(cmd,&begin));
            vkCmdBindPipeline(cmd,VK_PIPELINE_BIND_POINT_COMPUTE,pipeline);
            vkCmdBindDescriptorSets(cmd,VK_PIPELINE_BIND_POINT_COMPUTE,layout,0,1,&ds,0,nullptr);
            vkCmdDispatch(cmd,n/64,1,1);
            VkMemoryBarrier memoryBarrier={VK_STRUCTURE_TYPE_MEMORY_BARRIER};
            memoryBarrier.srcAccessMask=VK_ACCESS_SHADER_WRITE_BIT;memoryBarrier.dstAccessMask=VK_ACCESS_HOST_READ_BIT;
            vkCmdPipelineBarrier(cmd,VK_PIPELINE_STAGE_COMPUTE_SHADER_BIT,VK_PIPELINE_STAGE_HOST_BIT,0,1,&memoryBarrier,0,nullptr,0,nullptr);
            CALL(vkEndCommandBuffer(cmd));VkSubmitInfo submit={VK_STRUCTURE_TYPE_SUBMIT_INFO};submit.commandBufferCount=1;submit.pCommandBuffers=&cmd;
            CALL(vkQueueSubmit(q,1,&submit,VK_NULL_HANDLE));CALL(vkQueueWaitIdle(q));
            uint32_t mismatches=0;
            for(uint32_t i=0;i<n;++i){
                uint32_t slot=std::min(i,N-1);
                mismatches+=(data[5*N+2*i]!=data[slot] || data[5*N+2*i+1]!=data[N+slot]);
            }
            printf("epoch=%u mode=%d lanes=%u mismatches=%u\n",epoch,mode,n,mismatches);
            assert(mode==5 ? mismatches>1000000 : mismatches==0);
            vkDestroyPipeline(dev,pipeline,nullptr);vkDestroyShaderModule(dev,mod,nullptr);
        }
    }
    vkDestroyPipelineLayout(dev,layout,nullptr);vkDestroyDescriptorPool(dev,dp,nullptr);
    vkDestroyDescriptorSetLayout(dev,desc,nullptr);vkDestroyCommandPool(dev,pool,nullptr);
    vkDestroyBufferView(dev,paired,nullptr);vkUnmapMemory(dev,memory);vkDestroyBuffer(dev,buf,nullptr);vkFreeMemory(dev,memory,nullptr);
    vkDestroyDevice(dev,nullptr);vkDestroyInstance(instance,nullptr);
}
