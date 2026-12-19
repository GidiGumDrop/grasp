import structlog

log = structlog.get_logger()


def f(user):
    log.info(f"created {user.email}")
