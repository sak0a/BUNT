# City geometry experiments

These are isolated Linux tests, with no runtime switches, physical GPU execution or gameplay data. The [first-ordering and replay test](replay/README.md) at BUNT `8f3f976` used host metadata and one triangle per draw. Three follow-up tests investigate what it would take to remove those limits.

| Question | Experiment | Main limit |
|---|---|---|
| Can each mesh supply its own current depth range without a host read? | [Transform once and reduce vertices, or measure covered samples](bounds/README.md) | Cross-group positions are not freely available in a native mesh shader. The covered path repeats geometry. |
| Can a native group act before exporting? | [Order adjacent triangle records with cached depth keys](local/README.md) | Eligible depth-disjoint overlapping pairs and net compiler cost are unknown. |
| Can the visibility pass remove work from replay? | [Stable on-device compaction and indirect launch](tiles/README.md) | Even a smaller replay requires a visibility pass and synchronization. |

Start with [the command list](bounds/README.md#reproduce). The tests share [the CPU Vulkan setup](replay/device.h). The original test and [offline exclusions](screen/README.md) still run independently. Output counters describe only the fixtures. Before considering a real renderer change, establish stable identity, exact depth ordering and complete draw-state independence for the selected workload.
