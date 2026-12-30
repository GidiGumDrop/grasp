# react

| Rule | Finds |
|---|---|
| `react-no-dangerously-set-inner-html` | JSX elements setting `dangerouslySetInnerHTML` (excluding `<script type="application/ld+json">`) |
| `react-no-target-blank-without-rel` | `<a target="_blank">` elements without a `rel` attribute or props spread |

`react-no-target-blank-without-rel` checks that a `rel` attribute is present, not which tokens are
inside a dynamic `rel` string. Elements that spread `{...props}` are skipped because `rel` may be
supplied by the caller.
