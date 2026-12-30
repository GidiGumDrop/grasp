# nextjs

| Rule | Finds |
|---|---|
| `nextjs-no-sync-dynamic-api` | `cookies()`, `headers()` and `draftMode()` from `next/headers` called without `await` |
| `nextjs-no-head-in-app-router` | `next/head` or `next/document` imported under an `app/` directory |
| `nextjs-no-img-element` | raw `<img>` JSX elements outside `next/og` image routes |

Dynamic API calls stored in a variable and awaited on a later line are flagged by
`nextjs-no-sync-dynamic-api`. Files outside `app/` (such as `pages/`) may still import `next/head`.
