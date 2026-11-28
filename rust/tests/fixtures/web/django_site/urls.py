from django.urls import include, path

from . import views

urlpatterns = [
    path("", views.home),
    path("shop/", include("django_site.shop_urls")),
]
