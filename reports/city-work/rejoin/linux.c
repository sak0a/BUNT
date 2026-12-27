// The Windows validator loader is unreachable in the Linux fixture. Run dxv externally.
#include <stdlib.h>
void *LoadLibraryW(const void *path) { abort(); }
void *GetProcAddress(void *module, const char *name) { abort(); }
