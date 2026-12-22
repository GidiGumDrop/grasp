from django.contrib.auth.decorators import permission_required
from django.shortcuts import render


@permission_required("shop.view_invoice")
def invoices(request):
    return render(request, "invoices.html", {"invoices": request.user.invoices.all()})
