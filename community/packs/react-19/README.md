# react-19

| Rule | Finds |
|---|---|
| `react-19-no-removed-calls` | `render`, `hydrate`, `unmountComponentAtNode` and `findDOMNode` of `react-dom`, and `createFactory` of `react` |

For a codebase that moves to React 19, or did and should not go back. Calls through `require` are not
found.
