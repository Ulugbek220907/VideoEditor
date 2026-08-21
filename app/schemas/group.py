from pydantic import BaseModel
from typing import Optional, List
from datetime import datetime
from .user import User
from .track import Track

class GroupBase(BaseModel):
    name: str
    description: Optional[str] = None
    is_public: bool = True

class GroupCreate(GroupBase):
    pass

class GroupUpdate(BaseModel):
    name: Optional[str] = None
    description: Optional[str] = None
    is_public: Optional[bool] = None

class Group(GroupBase):
    id: int
    owner_id: int
    created_at: datetime

    class Config:
        from_attributes = True

class GroupMember(BaseModel):
    group_id: int
    user_id: int
    role: str
    joined_at: datetime
    user: Optional[User] = None

    class Config:
        from_attributes = True

class GroupPlaylistTrackAdd(BaseModel):
    track_id: int
    position: Optional[int] = 0

class GroupPlaylistTrack(BaseModel):
    group_id: int
    track_id: int
    added_by: int
    position: int
    created_at: datetime
    track: Optional[Track] = None

    class Config:
        from_attributes = True
