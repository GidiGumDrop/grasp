# prisma

| Rule | Finds |
|---|---|
| `prisma-no-unsafe-raw-from-values` | `$queryRawUnsafe` or `$executeRawUnsafe` given an interpolated or concatenated SQL string |
| `prisma-no-client-in-function` | `new PrismaClient()` called inside a function or method instead of at module scope |

SQL built in a separate variable before calling `$queryRawUnsafe(sql)` is not flagged, nor is
`new PrismaClient()` inside an anonymous callback at module scope. A factory function intentionally
wrapped in a singleton initializer (such as `globalThis.prisma ?? createClient()`) can be accepted
in the baseline.
