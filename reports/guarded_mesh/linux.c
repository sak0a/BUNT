// The Linux unit test binary links the Windows validator loader. Stop if called.
// The runner validates every candidate separately with the official dxv.
#include <stdlib.h>
void *LoadLibraryW(const void *path) { abort(); }
void *GetProcAddress(void *module, const char *name) { abort(); }
