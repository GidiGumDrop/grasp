import structlog

log = structlog.get_logger()


def f(user):
    send(email=user.email)
