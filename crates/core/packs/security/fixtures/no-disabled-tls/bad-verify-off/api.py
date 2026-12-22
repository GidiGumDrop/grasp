import requests


def status(url):
    return requests.get(url, verify=False)
