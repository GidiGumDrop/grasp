from django.contrib import admin
from django.utils.html import format_html
from django.utils.safestring import mark_safe


class OrderAdmin(admin.ModelAdmin):
    list_display = ["customer_link", "divider"]

    def customer_link(self, order):
        return format_html('<a href="/customers/{}">{}</a>', order.customer_id, order.customer.name)

    def divider(self, order):
        return mark_safe("<hr>")
