from sqlalchemy import create_engine


def make_engine(url: str, debug: bool):
    return create_engine(url, echo=debug)
