# Legacy i686 syscall inventory

Experimental interface for the 32-bit kernel. Use the [SDK wrappers and service details](README.md) where possible. This snapshot records compatibility expectations for existing applications. There is no stable ABI promise.

Use int 0x80 with EAX set to the number. The three argument columns are EBX, ECX and EDX in order. Pointers and lengths are 32-bit, little-endian. The suffix * denotes input memory and > denotes writable output. A pair a/b packs a in the low 16 bits and b in the high 16 unless stated otherwise. Pass zero in unused registers. EAX returns a service result or a negative error as a 32-bit word. Treat ticks, bit masks and generations as unsigned values.

The gate column describes entry permission. T means Trusted only, R adds ReadOnly and Media, M adds Media only, A includes all four profiles. Q permits operation zero for everyone and other operations for Trusted. S permits play for Media and all operations for Trusted. D permits operations 2 through 4 for ReadOnly and Media and all operations for Trusted. Services still validate operation, owner, state and buffers.

| ID | Service | EBX | ECX | EDX | Gate |
|---|---|---|---|---|---|
| 1 | Exit | code | 0 | 0 | A |
| 4 | Console write | fd 1 | bytes* | length | A |
| 20 | PID | 0 | 0 | 0 | A |
| 50 | Key event | wait | 0 | 0 | A |
| 51 | 100 Hz ticks | 0 | 0 | 0 | A |
| 52 | Sleep | milliseconds | 0 | 0 | A |
| 53 | Console control | op | value | 0 | A |
| 54 | Text span | x,y,colour in low three bytes | text* | length | A |
| 55 | Cell span | x,y in low two bytes | cells* | count | A |
| 56 | Beep | Hz | milliseconds | 0 | A |
| 57 | Small read | path* | length | 1024 bytes> | R |
| 58 | Small save | path* | path length/data length | bytes* | T |
| 59 | Arguments | bytes> | capacity | 0 | A |
| 60 | Open window | title* | length | 0 | A |
| 61 | Window event | handle | Event> | wait | A |
| 62 | Draw | handle | Draw array* | count | A |
| 63 | Present | handle | 0 | 0 | A |
| 64 | Close window | handle | 0 | 0 | A |
| 65 | Open sized | title* | length | width/height | A |
| 66 | Yield | 0 | 0 | 0 | A |
| 67 | Set text clipboard | bytes* | length | 0 | T |
| 68 | Get text clipboard | bytes> | capacity | 0 | T |
| 69 | Retired, returns -38 | 0 | 0 | 0 | T |
| 70 | Working directory | path> | capacity >=105 | 0 | A |
| 71 | Launch | command* | length | 0 | T |
| 72 | PTY control | op | handle or 0 | rows or 0 | T |
| 73 | PTY render | PTY | window | scroll | T |
| 74 | PTY key | PTY | event | 0 | T |
| 75 | PTY paste | PTY | bytes* | length | T |
| 76 | PTY copy | PTY | start | end | T |
| 77 | PTY state | PTY | op | 0 | T |
| 78 | List | path* or 0 | length/offset, bit 15 hides volume folder | Listing> | R |
| 79 | Change directory | path* | length | 0 | R |
| 80 | Directory mutation | path* | length | op | T |
| 81 | Transfer or mutation | Transfer* | 220 | 0 | T |
| 82 | Volume epoch | 0 | 0 | 0 | R |
| 83 | File clipboard | op | selection* or > | 3468 | T |
| 84 | Theme | op | theme* or > | 8 | Q |
| 85 | Resize limits | window | min width/height | max width/height | A |
| 86 | Accept resize | window | width/height | 0 | A |
| 87 | Heap break | end or 0 | 0 | 0 | A |
| 88 | Whole read | FileRequest* | 20 | 0 | R |
| 89 | Whole save | FileRequest* | 20 | 0 | T |
| 90 | Whole file size | FileRequest* | 20 | 0 | R |
| 91 | Range read | Request* | 24 | 0 | R |
| 92 | Range write | Request* | 24 | 0 | T |
| 93 | Stream size | Request* | 24 | 0 | R |
| 94 | Set length | Request* | 24 | 0 | T |
| 95 | Capability mask | 0 | 0 | 0 | A |
| 96 | Audio query | 0 | 0 | 0 | Q |
| 97 | Open PCM | 0 | 0 | 0 | M |
| 98 | Write PCM | handle | stereo i16* | frame count | M |
| 99 | PCM control | handle | op | percent or 0 | M |
| 100 | System sounds | op | event or volume | 0 | S |
| 101 | Launch on volume | command* | length | epoch | T |
| 102 | Manage bundle | Transfer* | 220 | 0 | T |
| 103 | Drag and drop | op | selection* or > or 0 | 3468 or 0 | D |
| 104 | Pixel tile | window | Blit* | 20 | A |
| 105 | Message dialog | kind | message* | length | A |
| 106 | Wallpaper | op | request* or > | 112 | Q |
| 107 | Hardware snapshot or report | op | Snapshot> or epoch | 3092 or 0 | Q |
| 108 | Display preferences | op | mode + scale shifted by 8, or 0 | epoch or 0 | Q |
| 109 | Monitor | 0 snapshot or 1 end process | snapshot> or PID | 1808 or 0 | T |

Monitor operation 0 copies a [snapshot](../src/monitor_protocol.rs) to a writable user buffer and renews the desktop volume scan request. Operation 1 takes another process's PID and requests termination. Both operations require a trusted desktop caller. The history includes samples from before the app opened.

The two whole-file and positional request formats share the first five u32 fields (path pointer, path length, data pointer, data length, volume epoch). Positional requests append a byte offset. Reads require writable data. Writes require readable data. Size queries use zero data and length. Resize uses zero data and the new length. See [shared definitions](../src/stream_protocol.rs).

Common errors include -9 for an invalid handle, -12 for allocation failure, -13 for denied access, -14 for inaccessible memory, -16 for a busy service, -19 for an unavailable device, -22 for invalid arguments and -116 for stale state. Unknown numbers reach -1 in the default dispatcher or -13 at the restricted profile gate. A queued desktop file operation checks its owner profile and volume again before execution. Additional service errors and limits are documented in the SDK.
