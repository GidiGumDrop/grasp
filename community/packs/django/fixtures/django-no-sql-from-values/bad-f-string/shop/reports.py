from django.db import connection


def revenue_by_country(country: str) -> list[tuple]:
    with connection.cursor() as cursor:
        cursor.execute(f"SELECT day, SUM(total) FROM shop_order WHERE country = '{country}' GROUP BY day")
        return cursor.fetchall()
