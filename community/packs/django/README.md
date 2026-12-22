# django

| Rule | Finds |
|---|---|
| `django-no-sql-from-values` | `cursor.execute`, `Model.objects.raw` and `RawSQL` given an f-string, `%` or `+` instead of params |
| `django-no-html-from-values` | `mark_safe` of text that was built from values |
| `django-no-dropped-login` | a view that had `login_required` or the like and has no such decorator now (needs `--base`) |

`cursor.execute` is known by its name, in files that import `connection` or `connections` from
`django.db`. SQL that is built in a variable first is not found.
