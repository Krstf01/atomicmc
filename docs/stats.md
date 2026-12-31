# How the Network is doing

`network stats` answers in one go how fast everything runs, in the game and in the console:

```text
> network stats
The whole Network in the last 10 seconds
  TPS: 20.0
  MSPT: average 8.7 ms, 95% 12.6 ms, slowest 21.1 ms, slowest Instance survival/main 6.7 ms
  Load: ticking 19% of a core
  Players: 4 of 150
  Ping: average 70 ms, median 9 ms, highest 247 ms (Dave)
  CPU: server 5% of 4 cores, whole system 9% of 4 cores
  RAM: server 1% (0.1 of 13.4 GB), whole system 3% (0.5 of 15.7 GB)
  Connection: sent 269 KB/s, received 0.0 KB/s
  survival: 2 of 2 awake, 3 players, 6.7 ms per tick, ticking 16% of a core, ping 87 ms
  lobby: 1 of 1 awake, 1 player, 1.5 ms per tick, ticking 2.9% of a core, ping 17 ms
```

| Command | Shows |
| --- | --- |
| `network stats` | Everything, with a row for each Service |
| `network stats survival` | A Service, with a row for each of its Instances that is awake |
| `network stats survival/main` | An Instance, with the ping of each player |
| `network stats survival 60` | The last 60 seconds instead of 10. Up to 300 |

What takes the most time comes first. In the game you need the permission `atomicmc.network.manage` where you are, and see all Services with it. Values to look after are yellow: fewer than 18 TPS, 50 ms per tick, a ping of 200 ms, and 90% of the processor or memory.

| Row | |
| --- | --- |
| TPS | Ticks per second by the clock. 20 is full speed. All Instances tick together, so there is only one value, and a slow Instance slows down the others. |
| MSPT | Milliseconds per tick. For the Network, this is the time from the beginning to the end of a tick. Several Instances can tick at once, so it is usually less than all of them together. The slowest Instance by average is named. |
| Load | How much of one processor core the ticks take. With several Instances it can be more than 100%. Sending, saving and making terrain happen beside the ticks and are not in it. |
| Ping | As in the list of players. It takes about a minute after joining to get to its real value. |
| CPU, RAM, Connection | What the server uses of what it may use, and the traffic of its players. These are only there for the whole server: all Instances are one program, so nobody can tell which of them has how much memory. On systems other than Linux and Windows they are missing. |

To see what the ticks of an Instance go into, use the [profiler](plugins.md#profiler). Programs read `/metrics` at the `metrics_bind` address instead.
