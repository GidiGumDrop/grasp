% Django: what lets data in as SQL or HTML, and who may open a view.

django_code(P) :- file(P, code, _).
django_call(at(P,L,N), O) :- call(at(P,L,N), O, _, _), django_code(P).

rule("django-no-sql-from-values", error).
title("django-no-sql-from-values", "SQL is not put together from values").
why("django-no-sql-from-values", "Django escapes what is passed as params. What an f-string, `%` or `+` puts into the text itself is run as SQL.").
fix("django-no-sql-from-values", "Write %s in the SQL and pass the values as params, or use the ORM.").
applies("django-no-sql-from-values", "*.py").

% A cursor has no type that can be followed, so its calls are known by their name, in files
% that take a connection from Django.
django_sql_file(P) :- imports(_, ("django.db.connection";"django.db.connections"), at(P,_,_), _).
django_sql(at(P,L,N)) :- call(at(P,L,N), _, _, ("execute";"executemany")), django_sql_file(P).
django_sql(at(P,L,N)) :- call(at(P,L,N), F, _, "raw"), access(F, "raw", "objects", _, at(P,L,_)).
django_sql(S) :- target(S, ("django.db.models.expressions.RawSQL";"django.db.models.RawSQL")).
scope("django-no-sql-from-values", M) :- module(M, _, _).
violation("django-no-sql-from-values", O, S) :- django_sql(S), arg(S, 0, other), django_call(S, O).

rule("django-no-html-from-values", error).
title("django-no-html-from-values", "Text built from values is not marked as safe HTML").
why("django-no-html-from-values", "mark_safe turns escaping off for the whole text, so a value with a <script> in it is run by whoever opens the page.").
fix("django-no-html-from-values", "Use format_html(\"<b>{}</b>\", value), which escapes each value.").
applies("django-no-html-from-values", "*.py").

scope("django-no-html-from-values", M) :- module(M, _, _).
violation("django-no-html-from-values", O, S) :-
    target(S, ("django.utils.safestring.mark_safe";"django.utils.safestring.SafeString")),
    arg(S, 0, other), django_call(S, O).

rule("django-no-dropped-login", error).
title("django-no-dropped-login", "A view does not lose the decorator that asks for a login").
why("django-no-dropped-login", "The view still works and its tests still pass, so a page opened to everyone by accident goes unnoticed.").
fix("django-no-dropped-login", "Put the decorator back. If the page is meant to be public now, accept it in the baseline.").
applies("django-no-dropped-login", "*.py").

django_login(("login_required";"permission_required";"user_passes_test";"staff_member_required")).
django_guarded(F) :- decorated(F, D), named(D, N), django_login(N).
django_guarded(F) :- decorated(F, D), django_login_path(D).
django_login_path(("django.contrib.auth.decorators.login_required";"django.contrib.auth.decorators.permission_required")).
django_login_path(("django.contrib.auth.decorators.user_passes_test";"django.contrib.admin.views.decorators.staff_member_required")).
scope("django-no-dropped-login", F) :- was(decorated(F, D)), django_login_path(D).
violation("django-no-dropped-login", F, At) :-
    was(decorated(F, D)), django_login_path(D), not django_guarded(F), def(F, _, _, At).
