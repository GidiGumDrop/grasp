from django.contrib import admin
from django.utils.safestring import mark_safe


class OrderAdmin(admin.ModelAdmin):
    list_display = ["customer_link"]

    def customer_link(self, order):
        return mark_safe(f'<a href="/customers/{order.customer_id}">{order.customer.name}</a>')
