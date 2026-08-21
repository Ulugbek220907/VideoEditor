from sqlalchemy import Column, Integer, String, DateTime, ForeignKey
from sqlalchemy.orm import relationship
from sqlalchemy.sql import func
from app.db.database import Base

class Track(Base):
    __tablename__ = "tracks"

    id = Column(Integer, primary_key=True, index=True)
    title = Column(String, index=True, nullable=False)
    artist_name = Column(String, index=True, nullable=False)
    audio_url = Column(String, nullable=False)
    cover_url = Column(String, nullable=True)
    genre = Column(String, index=True, nullable=True)
    duration = Column(Integer, nullable=True) # in seconds
    publisher_id = Column(Integer, ForeignKey("users.id"))
    created_at = Column(DateTime(timezone=True), server_default=func.now())

    publisher = relationship("User", back_populates="tracks")
    likes = relationship("Like", back_populates="track")

class Like(Base):
    __tablename__ = "likes"
    
    user_id = Column(Integer, ForeignKey("users.id"), primary_key=True)
    track_id = Column(Integer, ForeignKey("tracks.id"), primary_key=True)
    created_at = Column(DateTime(timezone=True), server_default=func.now())
    
    track = relationship("Track", back_populates="likes")

class PlayHistory(Base):
    __tablename__ = "play_history"
    
    id = Column(Integer, primary_key=True, index=True)
    user_id = Column(Integer, ForeignKey("users.id"))
    track_id = Column(Integer, ForeignKey("tracks.id"))
    played_at = Column(DateTime(timezone=True), server_default=func.now())
