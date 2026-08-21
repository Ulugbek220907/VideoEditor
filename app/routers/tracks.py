from fastapi import APIRouter, Depends, HTTPException
from sqlalchemy.orm import Session
from typing import List, Optional
from app.db.database import get_db
from app.models.track import Track, Like, PlayHistory
from app.models.user import User
from app.schemas.track import TrackCreate, Track as TrackSchema
from app.routers.deps import get_current_user

router = APIRouter()

@router.get("/", response_model=List[TrackSchema])
def get_tracks(
    skip: int = 0, 
    limit: int = 20, 
    search: Optional[str] = None,
    genre: Optional[str] = None,
    db: Session = Depends(get_db)
):
    query = db.query(Track)
    if search:
        query = query.filter((Track.title.ilike(f"%{search}%")) | (Track.artist_name.ilike(f"%{search}%")))
    if genre:
        query = query.filter(Track.genre.ilike(f"%{genre}%"))
        
    tracks = query.offset(skip).limit(limit).all()
    return tracks

@router.post("/", response_model=TrackSchema)
def create_track(track_in: TrackCreate, db: Session = Depends(get_db), current_user: User = Depends(get_current_user)):
    if not current_user.is_publisher:
        raise HTTPException(status_code=403, detail="Only publishers can upload tracks")
        
    # Basic validation of MIME type could be added here if checking the actual URL
    # For now, just trust the URL ends with an audio extension or similar
    
    db_track = Track(
        **track_in.dict(),
        publisher_id=current_user.id
    )
    db.add(db_track)
    db.commit()
    db.refresh(db_track)
    return db_track

@router.get("/{track_id}", response_model=TrackSchema)
def get_track(track_id: int, db: Session = Depends(get_db)):
    track = db.query(Track).filter(Track.id == track_id).first()
    if not track:
        raise HTTPException(status_code=404, detail="Track not found")
    return track

@router.delete("/{track_id}")
def delete_track(track_id: int, db: Session = Depends(get_db), current_user: User = Depends(get_current_user)):
    track = db.query(Track).filter(Track.id == track_id).first()
    if not track:
        raise HTTPException(status_code=404, detail="Track not found")
    if track.publisher_id != current_user.id:
        raise HTTPException(status_code=403, detail="Not authorized to delete this track")
        
    db.delete(track)
    db.commit()
    return {"message": "Track deleted"}

@router.post("/{track_id}/like")
def like_track(track_id: int, db: Session = Depends(get_db), current_user: User = Depends(get_current_user)):
    track = db.query(Track).filter(Track.id == track_id).first()
    if not track:
        raise HTTPException(status_code=404, detail="Track not found")
        
    like = db.query(Like).filter(Like.user_id == current_user.id, Like.track_id == track_id).first()
    if like:
        raise HTTPException(status_code=400, detail="Already liked this track")
        
    new_like = Like(user_id=current_user.id, track_id=track_id)
    db.add(new_like)
    db.commit()
    return {"message": "Track liked"}

@router.delete("/{track_id}/like")
def unlike_track(track_id: int, db: Session = Depends(get_db), current_user: User = Depends(get_current_user)):
    like = db.query(Like).filter(Like.user_id == current_user.id, Like.track_id == track_id).first()
    if not like:
        raise HTTPException(status_code=400, detail="Not liked yet")
        
    db.delete(like)
    db.commit()
    return {"message": "Track unliked"}

@router.post("/{track_id}/play")
def record_play(track_id: int, db: Session = Depends(get_db), current_user: User = Depends(get_current_user)):
    track = db.query(Track).filter(Track.id == track_id).first()
    if not track:
        raise HTTPException(status_code=404, detail="Track not found")
        
    history = PlayHistory(user_id=current_user.id, track_id=track_id)
    db.add(history)
    db.commit()
    return {"message": "Play recorded"}
