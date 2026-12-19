% Not part of the codebase: generated, and full of one-off data fixes.
exclude("migrations/*").

% Vocabulary shared by the rules.
app(M) :- within(M,"polar").
app_def(S,K,M,At) :- def(S,K,M,At), app(M).

subclass(C,B) :- base(C,B).
subclass(C,B) :- base(C,X), subclass(X,B), def(X,class,_,_).

model(C)  :- subclass(C,"polar.kit.db.models.base.Model").
schema(C) :- subclass(C,"polar.kit.schemas.Schema").
error_class(C) :- subclass(C,"polar.exceptions.PolarError").
