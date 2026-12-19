from polar.worker import TaskPriority, actor


@actor(actor_name="thing.created")
async def thing_created(thing_id: int) -> None: ...


@actor(actor_name="thing.created.v2")
async def thing_created_v2(thing_id: int) -> None: ...
