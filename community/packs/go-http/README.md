# go-http

| Rule | Finds |
|---|---|
| `go-http-no-default-client` | `http.Get`, `Head`, `Post` and `PostForm`, which wait forever |
| `go-http-no-bare-server` | `http.ListenAndServe`, `Serve` and their TLS versions, which cannot be given timeouts |

Both warn only: a tool that runs once can do without. An `http.Client{}` or `http.Server{}` that is
written out without a timeout is not found.
