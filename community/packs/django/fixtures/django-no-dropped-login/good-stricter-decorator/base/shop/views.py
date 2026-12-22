from django.contrib.auth.decorators import login_required
from django.shortcuts import render


@login_required
def invoices(request):
    return render(request, "invoices.html", {"invoices": request.user.invoices.all()})
