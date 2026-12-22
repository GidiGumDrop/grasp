import requests


def fetch(url: str, **options) -> bytes:
    return requests.get(url, **options).content
