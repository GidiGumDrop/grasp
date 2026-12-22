import requests

RATES = "https://api.example.com/rates"


def exchange_rate(currency: str) -> float:
    response = requests.get(RATES, params={"currency": currency})
    response.raise_for_status()
    return response.json()["rate"]
