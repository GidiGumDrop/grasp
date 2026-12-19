from polar.worker import TaskPriority, actor


@actor(actor_name="thing.created")
async def on_created(thing_id: int) -> None: ...
