# One import in the wrong place

[Watch the 30-second demo](grasp.mp4). The animation uses excerpts from actual CLI
output. It shows a Python project in which three modules use the same Redis client.

| Time | What happens |
| --- | --- |
| 0–8 s | Orders, invoices and sessions all use `app.redis_store`. |
| 8–12.5 s | `grasp init` learns that only the wrapper imports Redis. |
| 12.5–19.5 s | A direct import in `app/cart.py` triggers the `gateways` rule. |
| 19.5–26.5 s | The agent imports `get` from the wrapper and the check passes. |
| 26.5–30 s | Try `grasp scan` in your own repository. |

From the repository root, run `docs/demo/replay.sh target/release/grasp` to create
a temporary project and verify both verdicts. No Redis server or Python packages are needed.

[The animation](index.html) and [original score](score.mjs) are editable.
Run [render.sh](render.sh) with Node 22+, npm, Chrome and FFmpeg installed to
rebuild the video and the inline GIF. It downloads the pinned fonts, GSAP and HyperFrames to render locally.
