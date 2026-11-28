from fastapi import APIRouter

from shop.core.settings import get_settings
from shop.services.orders import get_order

router = APIRouter(prefix="/orders")


@router.get("/{order_id}")
def read_order(order_id: int):
    return get_order(order_id, get_settings())


@router.post("/")
def create_order():
    return None
