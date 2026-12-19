import structlog

log = structlog.get_logger()


def f(t):
    log.error("failed", access_token=t)
