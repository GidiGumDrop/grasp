import requests

RATES = "https://api.example.com/rates"


def exchange_rate(currency: str) -> float:
    response = requests.get(RATES, params={"currency": currency}, timeout=(3, 30))
    response.raise_for_status()
    return response.json()["rate"]


def send_all(url: str, invoices: list[dict]) -> None:
    session = requests.Session()
    for invoice in invoices:
        session.post(url, json=invoice, timeout=30).raise_for_status()
