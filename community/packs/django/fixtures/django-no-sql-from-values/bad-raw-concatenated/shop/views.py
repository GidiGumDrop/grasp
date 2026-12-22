from shop.models import Order


def search(request):
    term = request.GET["q"]
    return Order.objects.raw("SELECT * FROM shop_order WHERE reference LIKE '%" + term + "%'")
