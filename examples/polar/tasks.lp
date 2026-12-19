% Background jobs outlive the deploy that enqueued them.

rule("actor-names-stable", error).
title("actor-names-stable", "A queued job's actor name may not disappear").
why("actor-names-stable", "Jobs already in the queue carry the old name; after the deploy no worker can run them.").
fix("actor-names-stable", "Add the new actor next to the old one, deploy, let the old queue drain, then remove the old one.").
applies("actor-names-stable", "polar/*tasks*.py").

actor_name(N) :- call(S,F,decorator,_), target(S,"polar.worker.actor"), arg(S,"actor_name",str(N)), def(F,_,_,_).
old_actor(F,N,S) :- was(call(S,F,decorator,_)), was(target(S,"polar.worker.actor")), was(arg(S,"actor_name",str(N))).
scope("actor-names-stable", F) :- old_actor(F,_,_).
violation("actor-names-stable", F, S) :- old_actor(F,N,S), not actor_name(N).

rule("actor-parameters-optional", error).
title("actor-parameters-optional", "New parameters on an existing actor need a default").
why("actor-parameters-optional", "Jobs enqueued by the old code do not send the new argument.").
fix("actor-parameters-optional", "def resource_created(resource_id: UUID, source: str | None = None)").
applies("actor-parameters-optional", "polar/*tasks*.py").

scope("actor-parameters-optional", F) :- actor(F), was(def(F,_,_,_)).
violation("actor-parameters-optional", F, At) :- actor(F), was(def(F,_,_,_)), param(F,_,P), not was(param(F,_,P)), not optional(F,P), def(F,_,_,At).

rule("high-priority-is-checkout", error).
title("high-priority-is-checkout", "TaskPriority.HIGH is for the checkout path").
why("high-priority-is-checkout", "Slow work on the high-priority queue delays customers who are paying.").
fix("high-priority-is-checkout", "Use MEDIUM, or LOW for analytics, exports and backfills.").
applies("high-priority-is-checkout", "polar/*tasks*.py").

high(F,S) :- call(S,F,decorator,_), arg(S,"priority",ref("polar.worker._queues.TaskPriority.HIGH")), actor(F).
scope("high-priority-is-checkout", F) :- actor(F).
violation("high-priority-is-checkout", F, S) :- high(F,S), def(F,_,M,_), not within(M,"polar.checkout").

rule("locks-outside-integrations", error).
title("locks-outside-integrations", "Row locks are taken by the owner of the unit of work").
why("locks-outside-integrations", "A lock hidden in a processor helper is invisible to the caller that has to release it.").
fix("locks-outside-integrations", "Move with_for_update to the task or service that starts the work.").
applies("locks-outside-integrations", "polar/integrations/*.py").

locks(F,S) :- call(S,F,body,"with_for_update"), app_def(F,_,_,_).
scope("locks-outside-integrations", F) :- locks(F,_).
violation("locks-outside-integrations", F, S) :- locks(F,S), def(F,_,M,_), within(M,"polar.integrations").

rule("log-no-personal-data", error).
title("log-no-personal-data", "Logs carry ids and outcomes, not personal data or secrets").
why("log-no-personal-data", "Telemetry is copied to third parties and kept for a long time (ADR-0013).").
fix("log-no-personal-data", "Log customer_id instead of the email; log counts or field names instead of contents.").
applies("log-no-personal-data", "polar/*.py").

log_level("debug"). log_level("info"). log_level("warning"). log_level("warn"). log_level("error"). log_level("exception").
logger(L) :- named(L,("log";"logger")), def(L,variable,_,_).
logs(S,O) :- call(S,O,_,V), log_level(V), on(S,L), logger(L), app_def(O,_,_,_).
personal("email"). personal("password"). personal("secret"). personal("token"). personal("phone"). personal("otp").
personal("customer_email"). personal("user_email"). personal("api_key"). personal("access_token"). personal("billing_address"). personal("tax_id"). personal("ip_address").
scope("log-no-personal-data", O) :- logs(_,O).
violation("log-no-personal-data", O, S) :- logs(S,O), arg(S,K,_), personal_key(K).
violation("log-no-personal-data", O, S) :- logs(S,O), arg(S,_,attr(K)), personal_key(K).
personal_key(N) :- personal(N).
personal_key(N) :- last_word(N,("email";"password";"secret")).

rule("scopes-in-two-deploys", error).
title("scopes-in-two-deploys", "A new auth scope ships one deploy before it is used").
why("scopes-in-two-deploys", "During a rolling deploy, old processes reject credentials that carry a scope they do not know (ADR-0015).").
fix("scopes-in-two-deploys", "Add the Scope member alone, deploy, then require or grant it in a second change.").
applies("scopes-in-two-deploys", "polar/auth/scope.py").

new_scope(V) :- member(V,"polar.auth.scope.Scope"), def(V,variable,_,_), not was(def(V,variable,_,_)), was(def("polar.auth.scope.Scope",class,_,_)).
scope("scopes-in-two-deploys", V) :- member(V,"polar.auth.scope.Scope"), was(member(V,"polar.auth.scope.Scope")).
violation("scopes-in-two-deploys", O, At) :- new_scope(V), ref(O,V,_), app_def(O,_,M,At), M != "polar.auth.scope".
