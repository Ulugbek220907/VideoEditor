window.FeedView = {
    async init() {
        try {
            const tracks = await API.get('/tracks');
            const grid = document.getElementById('feed-grid');
            grid.innerHTML = tracks.map(track => `
                <div class="card" onclick='Player.playTrack(${JSON.stringify(track).replace(/'/g, "&apos;")})'>
                    <img src="${track.cover_url || '/placeholder.png'}" alt="Cover">
                    <div class="card-title">${track.title}</div>
                    <div class="card-subtitle">${track.artist_name}</div>
                </div>
            `).join('');
        } catch (e) {
            console.error(e);
        }
    }
};
