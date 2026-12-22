import requests


def send_all(url: str, invoices: list[dict]) -> None:
    session = requests.Session()
    for invoice in invoices:
        session.post(url, json=invoice).raise_for_status()
