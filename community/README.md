# Community packs

Rules for one library or framework each, for everyone who uses it.

| Pack | Language | What it finds |
|---|---|---|
| [django](packs/django) | Python | SQL and HTML built from values, and views that lost their login |
| [go-http](packs/go-http) | Go | HTTP clients and servers without any timeout |
| [react-19](packs/react-19) | TypeScript, JavaScript | calls that React 19 removed |
| [requests](packs/requests) | Python | HTTP calls that can wait forever |

```bash
grasp pack search
grasp pack add django
```

`grasp pack add django` fetches the pack from the release that your grasp was built from, so it works
from the first release that has this directory on. In a checkout of this repository,
`grasp pack add ./community/packs/django` works now. [docs/packs.md](../docs/packs.md) says what is
checked and how updates work.

## What they find in real code

Each pack was run on open source projects, and every finding was read. These are from December 2026:

| Pack | Project | Findings |
|---|---|---|
| `django` | [saleor](https://github.com/saleor/saleor/tree/30e96205b5ec2045a8f298aea62f831a296eecfe) | 1: `cursor.execute(f"...{qunatity}...")` in `saleor/discount/models.py:476` |
| `django` | [bakerydemo](https://github.com/wagtail/bakerydemo/tree/b9db42707b62473786a4583d491ecb36aa327972) | none |
| `requests` | [httpie](https://github.com/httpie/cli/tree/5b604c37c6c67e18e7c3e9aee6c88a8c22b98345) | 2: the update check in `httpie/internal/update_warnings.py:44`, and `docs/contributors/fetch.py:200` |
| `requests` | [requests](https://github.com/psf/requests/tree/76dfda3dbbe33933fa68700320ad889a3b97aa6a), [saleor](https://github.com/saleor/saleor/tree/30e96205b5ec2045a8f298aea62f831a296eecfe) | none |
| `go-http` | [hugo](https://github.com/gohugoio/hugo/tree/9d04fd0d58665d06511cdae29a53a075de33d32f) | 2: `commands/server.go:493` and `livereload/gen/main.go:26` |
| `go-http` | [alertmanager](https://github.com/prometheus/alertmanager/tree/448acfea2e7a9ac15e4b2d678a7e5e6e552e1700), [whoami](https://github.com/traefik/whoami/tree/1ce75d01b6978863647da42557a707a479da3a51) | none |
| `react-19` | [react-modal](https://github.com/reactjs/react-modal/tree/e66ab51b65e6c03d9dfa283f026da1c7f9f6c9b0) | 38, of which one in the library: `src/components/Modal.js:200` |
| `react-19` | [react-redux](https://github.com/reduxjs/react-redux/tree/7b9c302c827718ea4abd6dc66ba3dccce38495b2), [saleor](https://github.com/saleor/saleor/tree/30e96205b5ec2045a8f298aea62f831a296eecfe) | none |

To add a pack or improve one, see [CONTRIBUTING.md](CONTRIBUTING.md).
