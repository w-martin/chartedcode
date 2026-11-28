from django.views import View


def home(request):
    return None


def checkout(request):
    return None


class CartView(View):
    def get(self, request):
        return None

    def post(self, request):
        return None
