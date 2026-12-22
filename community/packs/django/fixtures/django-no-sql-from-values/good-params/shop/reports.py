from django.db import connection

from shop.models import Order


def revenue_by_country(country: str) -> list[tuple]:
    with connection.cursor() as cursor:
        cursor.execute(
            "SELECT day, SUM(total) FROM shop_order WHERE country = %s GROUP BY day",
            [country],
        )
        return cursor.fetchall()


def by_reference(term: str):
    return Order.objects.raw("SELECT * FROM shop_order WHERE reference = %s", [term])
