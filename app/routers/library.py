from fastapi import APIRouter, Depends
from sqlalchemy.orm import Session
from typing import List
from app.db.database import get_db
from app.models.track import Track, Like, PlayHistory
from app.models.playlist import Playlist
from app.models.user import User
from app.schemas.track import Track as TrackSchema
from app.schemas.playlist import Playlist as PlaylistSchema
from app.routers.deps import get_current_user

router = APIRouter()

@router.get("/likes", response_model=List[TrackSchema])
def get_liked_songs(db: Session = Depends(get_db), current_user: User = Depends(get_current_user)):
    likes = db.query(Like).filter(Like.user_id == current_user.id).all()
    tracks = [like.track for like in likes]
    return tracks

@router.get("/recent", response_model=List[TrackSchema])
def get_recent_plays(db: Session = Depends(get_db), current_user: User = Depends(get_current_user)):
    # Get last 50 played tracks
    history = db.query(PlayHistory).filter(PlayHistory.user_id == current_user.id).order_by(PlayHistory.played_at.desc()).limit(50).all()
    # deduplicate while preserving order
    seen = set()
    tracks = []
    for h in history:
        if h.track_id not in seen:
            seen.add(h.track_id)
            track = db.query(Track).filter(Track.id == h.track_id).first()
            if track:
                tracks.append(track)
    return tracks

@router.get("/playlists", response_model=List[PlaylistSchema])
def get_user_playlists(db: Session = Depends(get_db), current_user: User = Depends(get_current_user)):
    playlists = db.query(Playlist).filter(Playlist.owner_id == current_user.id).all()
    return playlists
