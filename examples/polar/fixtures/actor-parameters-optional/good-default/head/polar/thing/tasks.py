from polar.worker import TaskPriority, actor


@actor(actor_name="thing.created")
async def thing_created(thing_id: int, source: str | None = None) -> None: ...
