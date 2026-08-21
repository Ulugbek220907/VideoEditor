from pydantic import BaseModel
from typing import Optional
from datetime import datetime
from .user import User

class TrackBase(BaseModel):
    title: str
    artist_name: str
    audio_url: str
    cover_url: Optional[str] = None
    genre: Optional[str] = None
    duration: Optional[int] = None

class TrackCreate(TrackBase):
    pass

class Track(TrackBase):
    id: int
    publisher_id: int
    created_at: datetime
    publisher: Optional[User] = None

    class Config:
        from_attributes = True
