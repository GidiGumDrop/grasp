# Community packs

Rules for one library or framework each, for everyone who uses it.

| Pack | Language | What it finds |
|---|---|---|
| [django](packs/django) | Python | SQL and HTML built from values, and views that lost their login |
| [go-http](packs/go-http) | Go | HTTP clients and servers without any timeout |
| [nextjs](packs/nextjs) | TypeScript, JavaScript | unawaited Next.js dynamic APIs, `next/head` in `app/`, and raw `<img>` tags |
| [prisma](packs/prisma) | TypeScript, JavaScript | `$queryRawUnsafe`/`$executeRawUnsafe` built from values, and `PrismaClient` inside functions |
| [pytest](packs/pytest) | Python | bare `pytest.raises(Exception)` without `match=` or binding, and `time.sleep` in tests |
| [react](packs/react) | TypeScript, JavaScript | `dangerouslySetInnerHTML` in JSX and `<a target="_blank">` without `rel` |
| [react-19](packs/react-19) | TypeScript, JavaScript | calls that React 19 removed |
| [requests](packs/requests) | Python | HTTP calls that can wait forever |
| [sqlalchemy](packs/sqlalchemy) | Python | `sqlalchemy.text(...)` built from values, and `echo=True` hardcoded on engines |
| [tokio](packs/tokio) | Rust | `block_on` called inside `async fn` (directly or via helpers), and `unbounded_channel` |

```bash
grasp pack search
grasp pack add django
```

`grasp pack add django` fetches the pack from the release that your grasp was built from, so it needs
v0.5.0 or newer (packs using JSX facts, `nextjs` and `react`, need v0.8.1 or newer). From a checkout
of this repository, use `grasp pack add ./community/packs/django`.
[docs/packs.md](../docs/packs.md) says what is checked and how updates work.

## What they find in real code

Each pack was run on open source projects, and every finding was read. These are from December 2026:

| Pack | Project | Findings |
|---|---|---|
| `django` | [saleor](https://github.com/saleor/saleor/tree/30e96205b5ec2045a8f298aea62f831a296eecfe) | 1: `cursor.execute(f"...{qunatity}...")` in `saleor/discount/models.py:476` |
| `django` | [bakerydemo](https://github.com/wagtail/bakerydemo/tree/b9db42707b62473786a4583d491ecb36aa327972) | none |
| `go-http` | [hugo](https://github.com/gohugoio/hugo/tree/9d04fd0d58665d06511cdae29a53a075de33d32f) | 2: `commands/server.go:493` and `livereload/gen/main.go:26` |
| `go-http` | [alertmanager](https://github.com/prometheus/alertmanager/tree/448acfea2e7a9ac15e4b2d678a7e5e6e552e1700), [whoami](https://github.com/traefik/whoami/tree/1ce75d01b6978863647da42557a707a479da3a51) | none |
| `nextjs` | [taxonomy](https://github.com/shadcn-ui/taxonomy/tree/298a8857c7128a0d121e7f699dfd729f23b3966d) | 2: synchronous `headers().get(...)` (Next.js 13 codebase; breaks on Next.js 15+) in `app/api/webhooks/stripe/route.ts:10`, and raw `<img>` in `components/mdx-components.tsx:100` |
| `nextjs` | [commerce](https://github.com/vercel/commerce/tree/f7521d57d29f0eb3d23c1399cf9bb299d61fcd21) | none |
| `prisma` | [prisma-examples](https://github.com/prisma/prisma-examples/tree/a39404ce1913bd81f99e1629f561343487743aeb) | 2: interpolated `$executeRawUnsafe` in `orm/postgis-express/prisma/test-environment.js:34` and `:66` |
| `prisma` | [taxonomy](https://github.com/shadcn-ui/taxonomy/tree/298a8857c7128a0d121e7f699dfd729f23b3966d) | none |
| `pytest` | [requests](https://github.com/psf/requests/tree/c184a0aa7339f34552864ca8adcd1b9b5191e9ea) | 4: bare `pytest.raises(Exception)` in `tests/test_testserver.py:147`, and 3 `time.sleep` calls in `tests/test_testserver.py` |
| `pytest` | [flask](https://github.com/pallets/flask/tree/49943b5a94413a530761350f04e896f76e8d620e) | none |
| `react` | [commerce](https://github.com/vercel/commerce/tree/f7521d57d29f0eb3d23c1399cf9bb299d61fcd21) | 2: `dangerouslySetInnerHTML` in `components/prose.tsx:5`, and `<a target="_blank">` without `rel` in `components/welcome-toast.tsx:21` |
| `react` | [react-redux](https://github.com/reduxjs/react-redux/tree/9b118e65713b308298c2fe2b21712893fed1ec5c), [react-modal](https://github.com/reactjs/react-modal/tree/e66ab51b65e6c03d9dfa283f026da1c7f9f6c9b0) | none |
| `react-19` | [react-modal](https://github.com/reactjs/react-modal/tree/e66ab51b65e6c03d9dfa283f026da1c7f9f6c9b0) | 38, of which one in the library: `src/components/Modal.js:200` |
| `react-19` | [react-redux](https://github.com/reduxjs/react-redux/tree/7b9c302c827718ea4abd6dc66ba3dccce38495b2), [saleor](https://github.com/saleor/saleor/tree/30e96205b5ec2045a8f298aea62f831a296eecfe) | none |
| `requests` | [httpie](https://github.com/httpie/cli/tree/5b604c37c6c67e18e7c3e9aee6c88a8c22b98345) | 2: the update check in `httpie/internal/update_warnings.py:44`, and `docs/contributors/fetch.py:200` |
| `requests` | [requests](https://github.com/psf/requests/tree/76dfda3dbbe33933fa68700320ad889a3b97aa6a), [saleor](https://github.com/saleor/saleor/tree/30e96205b5ec2045a8f298aea62f831a296eecfe) | none |
| `sqlalchemy` | [microblog](https://github.com/miguelgrinberg/microblog/tree/a975ef64864354867c88e0ed3a17ba7d17dca752), [full-stack-fastapi-template](https://github.com/fastapi/full-stack-fastapi-template/tree/7578e890e346fad139e34ce8900fd6b72ef7ccb1) | none |
| `tokio` | [reqwest](https://github.com/seanmonstar/reqwest/tree/eb60d768112eb575dc3717c9d477bea85056c6ac) | 1: `mpsc::unbounded_channel` in `src/blocking/client.rs:1471` |
| `tokio` | [axum](https://github.com/tokio-rs/axum/tree/133278535090f868058bdc2969e74d63a00fd6161) | none |

To add a pack or improve one, see [CONTRIBUTING.md](CONTRIBUTING.md).
