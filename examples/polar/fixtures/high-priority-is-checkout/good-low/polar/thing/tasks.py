from polar.worker import TaskPriority, actor


@actor(actor_name="x", priority=TaskPriority.LOW)
async def x() -> None: ...
