from polar.worker import TaskPriority, actor


@actor(actor_name="x", priority=TaskPriority.HIGH)
async def x() -> None: ...
