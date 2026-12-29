# Texture record pool

The game keeps 40,000 records of the textures its streaming knows and ends itself (`0x80000003` at `+0x3E425DA`) when one more is asked for, after a long session or a mission change (#436). With the Series X and PS5 Pro console choices the pool is made for 60,000. It uses about 0.65 MB of additional heap space.

Series S sizes that heap for less memory and keeps the original 40,000. Set `JAXE_TEXTURE_RECORDS=60000` before launch to raise it there too, or `JAXE_TEXTURE_RECORDS=40000` to keep the original size on any console choice. Other values keep the original size.

Extended play and reuse of the additional records remain unverified. The log line `hook: the title's texture record pool made` gives the count the game asked for and the one it got.
