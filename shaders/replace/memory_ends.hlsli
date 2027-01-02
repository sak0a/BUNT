// Ends of loops that come from memory.
//
// Our translation stops every such loop after 4,096 passes. A text in this folder does not go through the
// translator, and has no limit but the one it writes. Where the memory is not the title's yet, as when it gives
// one world back and loads the next, a loop then goes on for up to 2^32 passes, and Windows resets the card after
// seconds. With the title's own numbers nothing here changes a result.
#ifndef JAXE_MEMORY_ENDS_INCLUDED
#define JAXE_MEMORY_ENDS_INCLUDED

// The highest number a light can have. A cell of the light grid is 13 dwords: one whose bits name the words that
// are not 0, and 12 words of 32 lights.
static const uint LAST_LIGHT = 12u * 32u - 1u;

// A count read from memory, for a loop that takes `a_pass` of it in each pass (up to 4,095). Past 4,096 passes the
// loop ends there, as in the translation. A count for more than 1,048,576 passes is no list's, and none is taken.
// That these counts need an end, and both numbers, are from Coroq 9cc66fed4 (GPL-3.0-or-later).
uint own_count(uint count, uint a_pass)
{
    return count > 1048576u * a_pass ? 0u : min(count, 4096u * a_pass);
}

#endif
