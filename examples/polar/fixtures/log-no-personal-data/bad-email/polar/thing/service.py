import structlog

log = structlog.get_logger()


def f(user):
    log.info("created", email=user.email)
