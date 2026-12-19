import structlog

log = structlog.get_logger()


def f(user):
    log.info("created", user_id=user.id)
