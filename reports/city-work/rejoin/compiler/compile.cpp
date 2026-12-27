// Adapted from the sibling pixel raster harness. No commands or work are submitted.
#include <vulkan/vulkan.h>
#include <cstdio>
#include <cstdlib>
#include <vector>
#include <cstring>
#include <cassert>
#include <fstream>
#define CALL(x) do {auto status=(x);if(status!=VK_SUCCESS){fprintf(stderr,"line %d failed (%d)\n",__LINE__,int(status));std::exit(1);}} while(0)
constexpr unsigned N=128;
VkInstance instance;
VkPhysicalDevice gpu;
VkDevice dev;
VkShaderModule shader(const char* path) {
    std::ifstream f(path,std::ios::binary|std::ios::ate);assert(f.good());
    size_t len=f.tellg();std::vector<uint32_t> bytes(len/4);assert(bytes.size()*4==len);
    f.seekg(0);f.read((char*)bytes.data(),len);assert(f.good());
    VkShaderModuleCreateInfo s={VK_STRUCTURE_TYPE_SHADER_MODULE_CREATE_INFO};
    s.codeSize=len;s.pCode=bytes.data();VkShaderModule m;CALL(vkCreateShaderModule(dev,&s,nullptr,&m));return m;
}
int main(int argc,char **argv) {assert(argc==2);
    VkApplicationInfo app={VK_STRUCTURE_TYPE_APPLICATION_INFO};app.apiVersion=VK_API_VERSION_1_3;
    VkInstanceCreateInfo ci={VK_STRUCTURE_TYPE_INSTANCE_CREATE_INFO};ci.pApplicationInfo=&app;

    CALL(vkCreateInstance(&ci,nullptr,&instance));
    unsigned count=1;CALL(vkEnumeratePhysicalDevices(instance,&count,&gpu));assert(count==1);
    VkPhysicalDeviceSubgroupProperties sg={VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_SUBGROUP_PROPERTIES};
    VkPhysicalDeviceProperties2 props={VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_PROPERTIES_2};props.pNext=&sg;
    vkGetPhysicalDeviceProperties2(gpu,&props);
    printf("GPU %s, subgroup %u\n",props.properties.deviceName,sg.subgroupSize);
    assert(strstr(props.properties.deviceName,"Null hardware (RADV "));
    float priority=1.0;VkDeviceQueueCreateInfo queue={VK_STRUCTURE_TYPE_DEVICE_QUEUE_CREATE_INFO};
    queue.queueCount=1;queue.pQueuePriorities=&priority;
    VkPhysicalDeviceVulkan13Features f={VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_VULKAN_1_3_FEATURES};
    f.dynamicRendering=VK_TRUE;
    VkDeviceCreateInfo dc={VK_STRUCTURE_TYPE_DEVICE_CREATE_INFO};dc.pNext=&f;dc.queueCreateInfoCount=1;dc.pQueueCreateInfos=&queue;
    VkPhysicalDeviceMeshShaderFeaturesEXT meshExt={VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_MESH_SHADER_FEATURES_EXT};meshExt.meshShader=VK_TRUE;f.pNext=&meshExt;
    const char* ext="VK_EXT_mesh_shader";dc.enabledExtensionCount=1;dc.ppEnabledExtensionNames=&ext;
    CALL(vkCreateDevice(gpu,&dc,nullptr,&dev));
    VkFormat color=VK_FORMAT_R32G32B32A32_SFLOAT,ds=VK_FORMAT_UNDEFINED;
    VkPipelineLayoutCreateInfo li={VK_STRUCTURE_TYPE_PIPELINE_LAYOUT_CREATE_INFO};
    VkPipelineLayout layout;CALL(vkCreatePipelineLayout(dev,&li,nullptr,&layout));
    VkPipelineRenderingCreateInfo ri={VK_STRUCTURE_TYPE_PIPELINE_RENDERING_CREATE_INFO};ri.colorAttachmentCount=1;ri.pColorAttachmentFormats=&color;ri.depthAttachmentFormat=ri.stencilAttachmentFormat=ds;
    VkViewport viewport={0,0,float(N),float(N),0,1};VkRect2D rect={{0,0},{N,N}};
    VkPipelineViewportStateCreateInfo vs={VK_STRUCTURE_TYPE_PIPELINE_VIEWPORT_STATE_CREATE_INFO};vs.viewportCount=vs.scissorCount=1;vs.pViewports=&viewport;vs.pScissors=&rect;
    VkPipelineRasterizationStateCreateInfo rs={VK_STRUCTURE_TYPE_PIPELINE_RASTERIZATION_STATE_CREATE_INFO};rs.lineWidth=1;rs.cullMode=VK_CULL_MODE_NONE;
    VkPipelineMultisampleStateCreateInfo ms={VK_STRUCTURE_TYPE_PIPELINE_MULTISAMPLE_STATE_CREATE_INFO};ms.rasterizationSamples=VK_SAMPLE_COUNT_1_BIT;
    VkPipelineDepthStencilStateCreateInfo dz={VK_STRUCTURE_TYPE_PIPELINE_DEPTH_STENCIL_STATE_CREATE_INFO};
    VkPipelineColorBlendAttachmentState blend={};blend.colorWriteMask=15;
    VkPipelineColorBlendStateCreateInfo cb={VK_STRUCTURE_TYPE_PIPELINE_COLOR_BLEND_STATE_CREATE_INFO};cb.attachmentCount=1;cb.pAttachments=&blend;
    VkGraphicsPipelineCreateInfo gp={VK_STRUCTURE_TYPE_GRAPHICS_PIPELINE_CREATE_INFO};gp.pNext=&ri;
    gp.layout=layout;gp.pViewportState=&vs;
    gp.pRasterizationState=&rs;gp.pMultisampleState=&ms;gp.pDepthStencilState=&dz;gp.pColorBlendState=&cb;
    VkPipeline pipeline;
    auto mesh=shader(argv[1]),frag=shader("color.spv");
    VkPipelineShaderStageCreateInfo stages[]={
        {VK_STRUCTURE_TYPE_PIPELINE_SHADER_STAGE_CREATE_INFO,nullptr,0,VK_SHADER_STAGE_MESH_BIT_EXT,mesh,"main"},
        {VK_STRUCTURE_TYPE_PIPELINE_SHADER_STAGE_CREATE_INFO,nullptr,0,VK_SHADER_STAGE_FRAGMENT_BIT,frag,"main"}};
    gp.stageCount=2;gp.pStages=stages;
    CALL(vkCreateGraphicsPipelines(dev,VK_NULL_HANDLE,1,&gp,nullptr,&pipeline));
    vkDestroyShaderModule(dev,mesh,nullptr);vkDestroyShaderModule(dev,frag,nullptr);
    vkDestroyPipeline(dev,pipeline,nullptr);vkDestroyPipelineLayout(dev,layout,nullptr);
    vkDestroyDevice(dev,nullptr);vkDestroyInstance(instance,nullptr);
}
