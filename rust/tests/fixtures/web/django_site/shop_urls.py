from django.urls import path, re_path

from .views import CartView, checkout

urlpatterns = [
    path("cart/", CartView.as_view()),
    re_path(r"^checkout/$", checkout),
]
