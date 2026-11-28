from fastapi import Depends, FastAPI

from shop.api import routes
from shop.core.settings import Settings, get_settings

app = FastAPI()
app.include_router(routes.router, prefix="/v1")


@app.get("/health")
def health(settings: Settings = Depends(get_settings)):
    return {"debug": settings.debug}
