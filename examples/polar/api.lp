% The HTTP contract.

rule("schema-inherits-id", error).
title("schema-inherits-id", "Schemas get `id` from IDSchema").
why("schema-inherits-id", "IDSchema carries the shared type, description and example.").
fix("schema-inherits-id", "class Resource(IDSchema, TimestampedSchema, ResourceBase)").
applies("schema-inherits-id", "polar/*schemas*.py").

scope("schema-inherits-id", C) :- base(C,"polar.kit.schemas.IDSchema"), schema(C).
violation("schema-inherits-id", V, At) :- member(V,C), schema(C), named(V,"id"), var_type(V,T), id_type(T), app_def(V,variable,M,At), M != "polar.kit.schemas".
id_type("uuid.UUID"). id_type("pydantic.UUID4"). id_type("pydantic.types.UUID4").

rule("update-schema-omissible", error).
title("update-schema-omissible", "Optional update fields are Omissible[T] = MISSING").
why("update-schema-omissible", "`T | None = None` cannot tell \"leave it alone\" from \"clear it\", so a PATCH can wipe data.").
fix("update-schema-omissible", "name: Omissible[str] = MISSING, or Omissible[str | None] = MISSING when null may clear it.").
applies("update-schema-omissible", "polar/*schemas*.py").

update_schema(C) :- schema(C), named(C,N), last_word(N,"update"), app_def(C,class,_,_).
update_field(V) :- member(V,C), update_schema(C), def(V,variable,_,_).
scope("update-schema-omissible", C) :- update_schema(C).
violation("update-schema-omissible", V, At) :- update_field(V), defaults_to_none(V), def(V,_,_,At).
exemplar("update-schema-omissible", C) :- update_schema(C), member(V,C), ref(V,"polar.kit.versioning.Omissible",header).
field_call(V,S) :- call(S,V,header,_), target(S,("pydantic.Field";"pydantic.fields.Field")).
defaults_to_none(V) :- value(V,none).
defaults_to_none(V) :- field_call(V,S), arg(S,(0;"default"),none).

rule("enum-not-str", error).
title("enum-not-str", "Status fields use their enum").
why("enum-not-str", "str accepts typos and gives API clients no list of values.").
fix("enum-not-str", "status: ResourceStatus").
applies("enum-not-str", "polar/*schemas*.py").

enum_word("status").
enum_field(V) :- member(V,C), schema(C), app_def(V,variable,_,_), named(V,N), enum_word(N).
scope("enum-not-str", V) :- enum_field(V).
violation("enum-not-str", V, At) :- enum_field(V), var_type(V,"builtins.str"), def(V,_,_,At).

rule("output-schema-no-defaults", error).
title("output-schema-no-defaults", "Response schemas have no default values").
why("output-schema-no-defaults", "A default marks the field optional in OpenAPI, so generated clients get a wrongly optional field, and missing data goes unnoticed (ADR-0007).").
fix("output-schema-no-defaults", "Declare Field(description=...) without a default and have the model provide the value.").
applies("output-schema-no-defaults", "polar/*schemas*.py").

responds(C) :- call(S,F,decorator,V), verb(V), route(F,_), arg(S,"response_model",ref(C)), def(C,class,_,_).
input(T) :- param_type(F,_,T), route(F,_), schema(T).
input(T) :- input(C), member(V,C), var_type(V,T), schema(T).
input(B) :- input(C), base(C,B), schema(B).
output(C) :- responds(C), schema(C).
output(T) :- output(C), member(V,C), var_type(V,T), schema(T).
output(B) :- output(C), base(C,B), schema(B).
has_default(V) :- value(V,X), not field_call(V,_), plain(X).
has_default(V) :- field_call(V,S), arg(S,(0;"default"),X), X != ellipsis.
has_default(V) :- field_call(V,S), arg(S,"default_factory",_).
plain(none). plain(str(X)) :- value(_,str(X)). plain(int(X)) :- value(_,int(X)).
scope("output-schema-no-defaults", C) :- output(C), not input(C).
violation("output-schema-no-defaults", V, At) :- output(C), not input(C), member(V,C), has_default(V), not constant(V), app_def(V,variable,_,At).
% A Literal discriminator with its only value is a constant, not a missing default.
constant(V) :- ref(V,"typing.Literal",header).
constant(V) :- ref(V,"typing.ClassVar",header).

rule("no-global-errors-in-responses", error).
title("no-global-errors-in-responses", "Do not declare 401, 403 or a bare 422 in responses=").
why("no-global-errors-in-responses", "Authentication errors apply to every route and belong in one global change; a content-less 422 overwrites FastAPI's validation schema and breaks the generated client.").
fix("no-global-errors-in-responses", "Declare only errors this endpoint raises, each with a model: 409: {\"model\": CaseClosedError.schema()}").
applies("no-global-errors-in-responses", "polar/*endpoints*.py").

declares(F,S) :- call(S,F,decorator,V), verb(V), arg(S,"responses",_), route(F,_).
raises_itself(F) :- raises(F,_,_,_).
scope("no-global-errors-in-responses", F) :- declares(F,_).
violation("no-global-errors-in-responses", F, S) :- declares(F,S), arg(S,"responses",key(int(401))).
violation("no-global-errors-in-responses", F, S) :- declares(F,S), arg(S,"responses",key(int(422))), not arg(S,"responses",key(int(422),str("model"))).

rule("no-business-error-as-422", error).
title("no-business-error-as-422", "Never re-raise a business error as PolarRequestValidationError").
why("no-business-error-as-422", "422 means the payload was malformed. A conflict or missing resource has its own status code that clients branch on (ADR-0002).").
fix("no-business-error-as-422", "Let the PolarError propagate with its own status_code and declare it in responses=.").
applies("no-business-error-as-422", "polar/*.py").

validation_error("polar.exceptions.PolarRequestValidationError").
scope("no-business-error-as-422", F) :- raises(F,E,_,_), validation_error(E).
violation("no-business-error-as-422", F, At) :- raises(F,E,At,handler), validation_error(E), app_def(F,_,_,_).

rule("errors-have-status", error).
title("errors-have-status", "Errors an endpoint declares set a status code").
why("errors-have-status", "The default is 500, which Sentry reports as a crash, so an expected conflict pages someone.").
fix("errors-have-status", "super().__init__(\"This case is closed.\", 409)").
applies("errors-have-status", "polar/*.py").

declared_error(E) :- call(S,_,_,"schema"), on(S,E), error_class(E).
declared_error(E) :- raises(F,E,_,_), route(F,_), error_class(E).
passes_status(C) :- call(S,I,body,"__init__"), member(I,C), named(I,"__init__"), arg(S,(1;"status_code"),_).
passes_status(C) :- call(S,I,body,"__init__"), member(I,C), named(I,"__init__"), arg(S,"**",_).
has_status(C) :- passes_status(C).
has_status(C) :- base(C,B), has_status(B).
% The shared errors in polar.exceptions carry their status as a parameter default.
has_status(C) :- def(C,class,"polar.exceptions",_), member(I,C), named(I,"__init__"), optional(I,"status_code"), C != "polar.exceptions.PolarError".
scope("errors-have-status", E) :- declared_error(E).
violation("errors-have-status", E, At) :- declared_error(E), not has_status(E), app_def(E,class,_,At).

rule("typed-filters", error).
title("typed-filters", "Pass filters as typed attributes, not **filters.model_dump()").
why("typed-filters", "Unpacking hides renamed or missing filters from the type checker.").
fix("typed-filters", "service.list(session, auth_subject, organization_id=filters.organization_id)").
applies("typed-filters", "polar/*endpoints*.py").

query_schema(C) :- subclass(C,"polar.kit.versioning.QuerySchema").
takes_filters(F) :- param_type(F,_,C), query_schema(C), route(F,_).
scope("typed-filters", F) :- takes_filters(F).
violation("typed-filters", F, S) :- takes_filters(F), call(S,F,body,_), arg(S,"**",result(D)), call(D,_,_,"model_dump").

rule("filters-in-query-schema", error).
title("filters-in-query-schema", "List filters are grouped in a QuerySchema").
why("filters-in-query-schema", "Filters in a model are versioned, reused by export and reporting routes, and typed all the way to the service.").
fix("filters-in-query-schema", "filters: Annotated[ResourceListParams, Query()], with Field(None, description=...) per filter.").
applies("filters-in-query-schema", "polar/*endpoints*.py").

query_param(F,S) :- call(S,F,param,"Query"), route(F,_), call(D,F,decorator,"get"), arg(D,"response_model",ref("polar.kit.pagination.ListResource")).
bare_query(S) :- query_param(_,S), not arg(S,"include_in_schema",int(0)), arg(S,_,_).
scope("filters-in-query-schema", F) :- takes_filters(F).
violation("filters-in-query-schema", F, S) :- query_param(F,S), bare_query(S).
exemplar("filters-in-query-schema", F) :- takes_filters(F).

rule("destructive-marked", error).
title("destructive-marked", "Destructive MCP and CLI operations are marked").
why("destructive-marked", "The marker drives the CLI confirmation prompt and the MCP destructiveHint. Without it an agent deletes or refunds without asking.").
fix("destructive-marked", "openapi_extra=destructive() on the route, or destructive_when_equals(...) on the field.").
applies("destructive-marked", "polar/*endpoints*.py").

tool_tag("polar.openapi.APITag.mcp"). tool_tag("polar.openapi.APITag.cli").
tool(F) :- call(S,F,decorator,V), verb(V), arg(S,"tags",ref(T)), tool_tag(T), route(F,_).
tool(F) :- route(F,R), call(S,R,header,_), arg(S,"tags",ref(T)), tool_tag(T).
danger("delete"). danger("revoke"). danger("archive"). danger("disable"). danger("rotate"). danger("refund"). danger("cancel").
dangerous(F) :- tool(F), named(F,N), word(N,W), danger(W), call(_,F,decorator,("post";"put";"patch")).
marked(F) :- call(S,F,decorator,_), target(S,("polar.openapi.destructive";"polar.openapi.open_world")).
scope("destructive-marked", F) :- tool(F).
violation("destructive-marked", F, At) :- dangerous(F), not marked(F), def(F,_,_,At).

rule("private-tag-not-hidden", error).
title("private-tag-not-hidden", "Hide endpoints with APITag.private, not include_in_schema=False").
why("private-tag-not-hidden", "A hidden route disappears from the internal client and from schema checks too.").
fix("private-tag-not-hidden", "tags=[APITag.private]").
applies("private-tag-not-hidden", "polar/*endpoints*.py").

tagged(S) :- call(S,_,_,_), arg(S,"tags",ref(T)), member(T,"polar.openapi.APITag").
scope("private-tag-not-hidden", O) :- tagged(S), call(S,O,_,_).
violation("private-tag-not-hidden", F, S) :- route(F,_), call(S,F,decorator,_), arg(S,"include_in_schema",int(0)), app_def(F,_,_,_).
violation("private-tag-not-hidden", R, S) :- router(R), call(S,R,header,_), arg(S,"include_in_schema",int(0)), app_def(R,_,_,_).

rule("root-trailing-slash", error).
title("root-trailing-slash", "Root endpoints are \"/\", not \"\"").
why("root-trailing-slash", "Every collection URL ends in a slash; mixing forms causes redirects that drop the body of a POST.").
fix("root-trailing-slash", "@router.get(\"/\")").
applies("root-trailing-slash", "polar/*endpoints*.py").

scope("root-trailing-slash", F) :- call(S,F,decorator,_), route(F,_), arg(S,0,str("/")).
violation("root-trailing-slash", F, S) :- call(S,F,decorator,V), verb(V), route(F,_), arg(S,0,str("")), app_def(F,_,_,_).

rule("api-field-removed", error).
title("api-field-removed", "Response fields may not disappear").
why("api-field-removed", "Merchants already wrote code against this field, and the generated SDKs expose it.").
fix("api-field-removed", "Keep the field. Removing one is a breaking change a human must approve.").
applies("api-field-removed", "polar/*schemas*.py").

inherits_field(C,N) :- member(V,C), named(V,N), schema(C).
inherits_field(C,N) :- base(C,B), inherits_field(B,N), schema(C).
scope("api-field-removed", C) :- output(C), was(def(C,class,_,_)).
violation("api-field-removed", V, At) :- output(C), was(member(V,C)), was(named(V,N)), was(def(V,variable,_,At)), not inherits_field(C,N).
