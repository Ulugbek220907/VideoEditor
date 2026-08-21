from pydantic import BaseModel
from typing import Optional, List
from datetime import datetime
from .track import Track

class PlaylistBase(BaseModel):
    name: str
    description: Optional[str] = None
    cover_url: Optional[str] = None
    is_public: bool = True

class PlaylistCreate(PlaylistBase):
    pass

class PlaylistUpdate(BaseModel):
    name: Optional[str] = None
    description: Optional[str] = None
    cover_url: Optional[str] = None
    is_public: Optional[bool] = None

class Playlist(PlaylistBase):
    id: int
    owner_id: int
    created_at: datetime

    class Config:
        from_attributes = True

class PlaylistTrackAdd(BaseModel):
    track_id: int
    position: Optional[int] = 0

class PlaylistTrack(BaseModel):
    playlist_id: int
    track_id: int
    position: int
    track: Optional[Track] = None

    class Config:
        from_attributes = True
