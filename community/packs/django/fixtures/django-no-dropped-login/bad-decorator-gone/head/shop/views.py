from django.shortcuts import render


def invoices(request):
    return render(request, "invoices.html", {"invoices": request.user.invoices.all()})
