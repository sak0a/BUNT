#include "../replay/readout.h"

int main(int argc, char** argv) {
    if (argc == 2 && std::string(argv[1]) == "--winding") {
        Device ctx(false);
        auto p = pipeline(ctx,"color",VK_COMPARE_OP_LESS);
        Frame frame(ctx,false);
        frame.render(p,{0,8,0,0},1);
        frame.finish("flipped");
        vkDestroyPipeline(ctx.dev,p,nullptr);
        require(!errors.load(),"winding validation");
        return 0;
    }
    if (argc != 1) {
        require(argc == 2 && std::string(argv[1]) == "--compile-only","expected --compile-only");
        Device ctx(true);
        auto p = pipeline(ctx,"color",VK_COMPARE_OP_LESS);
        vkDestroyPipeline(ctx.dev,p,nullptr);
        return 0;
    }
    Device ctx(false);
    for (unsigned op=0; op<4; ++op) {
        auto p = pipeline(ctx,"color",comparisons[op]);
        for (unsigned scene=0; scene<9; ++scene) {
            Result reference{};
            for (unsigned phases : {0,1,8}) {
                std::string tag = std::to_string(op)+"-"+std::to_string(scene)+"-"+std::to_string(phases);
                for (unsigned diagnostic : {0,10}) {
                    Frame frame(ctx,op/2);
                    frame.render(p,{scene,phases,op/2,diagnostic},1);
                    Result actual = frame.finish(tag+(diagnostic ? "-slots" : "-draw"));
                    if (diagnostic) continue;
                    if (!phases) reference = actual;
                    require(reference.color == actual.color && reference.depth == actual.depth,tag);
                }
            }
        }
        vkDestroyPipeline(ctx.dev,p,nullptr);
    }
    require(!errors.load(),"validation errors");
}
